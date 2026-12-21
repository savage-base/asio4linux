import { STANDARD_BUFFERS, STANDARD_RATES, clamp } from "./format";
import type { AudioDevice, Backend, DeviceList, EngineConfig, RouteConnection, VirtualDevice } from "./types";

export function findDevice(devices: DeviceList, id: string): AudioDevice | undefined {
  return devices.devices.find((d) => d.id === id);
}

export function deviceName(devices: DeviceList, id: string): string {
  return findDevice(devices, id)?.name ?? id;
}

export function selectedDevices(config: Pick<EngineConfig, "input_devices" | "output_devices">, devices: DeviceList, role: "input" | "output"): AudioDevice[] {
  const ids = role === "input" ? config.input_devices : config.output_devices;
  return ids.map((id) => findDevice(devices, id)).filter((d): d is AudioDevice => !!d);
}

export function candidatesFor(devices: DeviceList, backend: Backend, role: "input" | "output"): AudioDevice[] {
  return devices.devices.filter((d) => {
    if (d.backend !== backend) return false;
    if (d.status === "unavailable" || d.status === "disconnected") return false;
    if (role === "input" ? d.input_channels <= 0 : d.output_channels <= 0) return false;
    return true;
  });
}

function isHdmi(d: AudioDevice): boolean {
  return d.kind === "hdmi" || /hdmi|displayport/i.test(d.name);
}

/** Sensible default devices for a backend: hardware first, avoiding HDMI sinks. */
export function defaultDevicesForBackend(backend: Backend, devices: DeviceList): { inputs: string[]; outputs: string[] } {
  if (backend === "jack") {
    const jack = devices.devices.find((d) => d.id === "jack:system");
    if (!jack) return { inputs: [], outputs: [] };
    return {
      inputs: jack.input_channels > 0 ? ["jack:system"] : [],
      outputs: jack.output_channels > 0 ? ["jack:system"] : [],
    };
  }
  const ins = candidatesFor(devices, backend, "input");
  const outs = candidatesFor(devices, backend, "output");
  let input: AudioDevice | undefined;
  let output: AudioDevice | undefined;
  if (backend === "pipewire") {
    const pwIns = ins.filter((d) => d.kind !== "virtual");
    const pwOuts = outs.filter((d) => d.kind !== "virtual");
    input = pwIns.find((d) => d.input_node && d.input_node === devices.default_source) ?? pwIns.find((d) => d.status === "available") ?? pwIns[0];
    output =
      pwOuts.find((d) => d.output_node && d.output_node === devices.default_sink) ??
      pwOuts.find((d) => d.status === "available" && !isHdmi(d)) ??
      pwOuts.find((d) => d.status === "available") ??
      pwOuts[0];
  } else {
    input = ins.find((d) => d.status === "available" && !isHdmi(d)) ?? ins.find((d) => d.status === "available") ?? ins[0];
    output = outs.find((d) => d.status === "available" && !isHdmi(d)) ?? outs.find((d) => d.status === "available") ?? outs[0];
  }
  return {
    inputs: input ? [input.id] : [],
    outputs: output ? [output.id] : [],
  };
}

/** Sample rates supported by every currently selected device in its role. */
export function supportedRates(config: EngineConfig, devices: DeviceList): number[] {
  const ins = selectedDevices(config, devices, "input");
  const outs = selectedDevices(config, devices, "output");
  const lists: number[][] = [];
  for (const d of ins) lists.push(d.input_sample_rates);
  for (const d of outs) lists.push(d.output_sample_rates);
  if (lists.length === 0) {
    if (config.backend === "pipewire") {
      const c = devices.pipewire_clock;
      if (c) {
        const allowed = c.allowed_rates?.length ? c.allowed_rates : [];
        // The graph can be forced to any standard rate; device support is
        // checked per selected node. With virtual devices only, all standard
        // rates are valid.
        const fromAllowed = allowed.length ? STANDARD_RATES.filter((r) => allowed.includes(r)) : [];
        return fromAllowed.length ? fromAllowed : STANDARD_RATES;
      }
      return STANDARD_RATES;
    }
    return [];
  }
  // If any selected device has unknown capabilities (no rates reported),
  // return an empty list so the UI does not offer invalid choices.
  if (lists.some((l) => l.length === 0)) return [];
  return STANDARD_RATES.filter((r) => lists.every((l) => l.includes(r)));
}

/** Buffer sizes supported by every selected device. */
export function supportedBuffers(config: EngineConfig, devices: DeviceList): number[] {
  const ins = selectedDevices(config, devices, "input");
  const outs = selectedDevices(config, devices, "output");
  const lists: number[][] = [...ins.map((d) => d.buffer_sizes), ...outs.map((d) => d.buffer_sizes)];
  if (lists.length === 0) {
    if (config.backend === "pipewire") {
      const c = devices.pipewire_clock;
      if (c) return STANDARD_BUFFERS.filter((b) => b >= c.min_quantum && b <= c.max_quantum);
      return STANDARD_BUFFERS.filter((b) => b >= 32);
    }
    return [];
  }
  if (lists.some((l) => l.length === 0)) return [];
  return STANDARD_BUFFERS.filter((b) => lists.every((l) => l.includes(b)));
}

export function bestValidRateBuffer(config: EngineConfig, devices: DeviceList): { sample_rate: number; buffer_frames: number } | null {
  const rates = supportedRates(config, devices);
  const buffers = supportedBuffers(config, devices);
  const rate = [48000, 44100, 96000, 88200, 176400, 192000].find((r) => rates.includes(r));
  const buffer = [256, 512, 128, 1024, 64, 2048, 32, 16].find((b) => buffers.includes(b));
  if (rate && buffer) return { sample_rate: rate, buffer_frames: buffer };
  if (rate && !buffers.length) return { sample_rate: rate, buffer_frames: config.buffer_frames };
  if (!rate && buffer) return { sample_rate: config.sample_rate, buffer_frames: buffer };
  return null;
}

/** Switch backend, select sensible devices and clamp rate/buffer to valid values. */
export function switchBackend(config: EngineConfig, backend: Backend, devices: DeviceList): EngineConfig {
  const next: EngineConfig = JSON.parse(JSON.stringify(config));
  next.backend = backend;
  const picked = defaultDevicesForBackend(backend, devices);
  next.input_devices = picked.inputs;
  next.output_devices = picked.outputs;

  if (backend !== "pipewire") {
    // Virtual devices are PipeWire nodes and routes to them are meaningless on
    // other backends; remove them cleanly when switching away.
    next.virtual_devices = [];
    next.routing.connections = next.routing.connections.filter((c) => !c.source.startsWith("vin:") && !c.destination.startsWith("vout:"));
    next.channel_names = Object.fromEntries(Object.entries(next.channel_names).filter(([k]) => !k.startsWith("vin:") && !k.startsWith("vout:")));
  }

  const best = bestValidRateBuffer(next, devices);
  if (best) {
    next.sample_rate = best.sample_rate;
    next.buffer_frames = best.buffer_frames;
    if (backend !== "alsa") next.periods = 2;
  } else if (backend === "pipewire") {
    next.sample_rate = 48000;
    next.buffer_frames = 256;
  }
  if (backend === "pipewire") next.sync.drift_compensation = next.sync.drift_compensation || true;
  return next;
}

export function setPrimary(list: string[], id: string): string[] {
  return [id, ...list.filter((x) => x !== id)];
}

export function addDevice(list: string[], id: string): string[] {
  return list.includes(id) ? list : [...list, id];
}

export function removeDevice(list: string[], id: string): string[] {
  return list.filter((x) => x !== id);
}

export function fmtClockDomain(id: string): string {
  if (id.startsWith("pipewire:")) return "PipeWire graph";
  if (id.startsWith("jack:")) return "JACK graph";
  return id.replace("alsa:", "").replace("card", "Card ");
}

/** Remove channels/routes/channel names that belong to a removed virtual device. */
export function removeVirtualDevice(config: EngineConfig, vdevId: string): EngineConfig {
  const next: EngineConfig = JSON.parse(JSON.stringify(config));
  next.virtual_devices = next.virtual_devices.filter((v) => v.id !== vdevId);
  const srcPrefix = `vin:${vdevId}:`;
  const dstPrefix = `vout:${vdevId}:`;
  next.routing.connections = next.routing.connections.filter((c) => !c.source.startsWith(srcPrefix) && !c.destination.startsWith(dstPrefix));
  next.channel_names = Object.fromEntries(Object.entries(next.channel_names).filter(([k]) => !k.startsWith(srcPrefix) && !k.startsWith(dstPrefix)));
  return next;
}

/** Remove routes and channel names that reference a removed physical device. */
export function removePhysicalDevice(config: EngineConfig, deviceId: string): EngineConfig {
  const next: EngineConfig = JSON.parse(JSON.stringify(config));
  next.input_devices = next.input_devices.filter((x) => x !== deviceId);
  next.output_devices = next.output_devices.filter((x) => x !== deviceId);
  const srcPrefix = `in:${deviceId}:`;
  const dstPrefix = `out:${deviceId}:`;
  next.routing.connections = next.routing.connections.filter((c) => !c.source.startsWith(srcPrefix) && !c.destination.startsWith(dstPrefix));
  next.channel_names = Object.fromEntries(Object.entries(next.channel_names).filter(([k]) => !k.startsWith(srcPrefix) && !k.startsWith(dstPrefix)));
  return next;
}

export function updateRoute(config: EngineConfig, source: string, destination: string, patch: Partial<RouteConnection> | null): EngineConfig {
  const next: EngineConfig = JSON.parse(JSON.stringify(config));
  const idx = next.routing.connections.findIndex((c) => c.source === source && c.destination === destination);
  if (patch === null) {
    if (idx >= 0) next.routing.connections.splice(idx, 1);
    return next;
  }
  if (idx >= 0) {
    next.routing.connections[idx] = { ...next.routing.connections[idx], ...patch, gain_db: clamp(patch.gain_db ?? next.routing.connections[idx].gain_db, -60, 12) };
  } else {
    next.routing.connections.push({ source, destination, gain_db: clamp(patch.gain_db ?? 0, -60, 12), enabled: patch.enabled ?? true });
  }
  return next;
}

export function routeKey(c: { source: string; destination: string }): string {
  return `${c.source}\u0000${c.destination}`;
}

export function nextVirtualId(name: string, existing: VirtualDevice[]): string {
  const base = (name || "virtual")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "_")
    .replace(/^_+|_+$/g, "") || "virtual";
  const ids = new Set(existing.map((v) => v.id));
  if (!ids.has(base)) return base;
  let n = 2;
  while (ids.has(`${base}_${n}`)) n++;
  return `${base}_${n}`;
}

export function deviceKindGlyph(kind: AudioDevice["kind"]): string {
  switch (kind) {
    case "usb":
      return "USB";
    case "professional":
      return "PRO";
    case "onboard":
      return "HDA";
    case "hdmi":
      return "HDMI";
    case "bluetooth":
      return "BT";
    case "virtual":
      return "VRT";
    default:
      return "DEV";
  }
}
