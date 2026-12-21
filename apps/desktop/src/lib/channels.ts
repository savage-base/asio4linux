// Client-side mirror of a4l-core's channel derivation, used by the Routing
// Matrix and Virtual Devices pages so they react to the *draft* configuration
// before it has been applied to the engine.

import type { AudioDevice, ChannelMeter, EngineConfig } from "./types";

export type ChannelSide = "source" | "destination";
export type ChannelKind = "physical_input" | "physical_output" | "virtual_input" | "virtual_output";

export interface ChannelInfo {
  id: string;
  name: string;
  default_name: string;
  side: ChannelSide;
  kind: ChannelKind;
  device_id: string | null;
  device_name: string;
  channel_index: number;
  channel_count: number;
  paired_with: string | null;
  group_key: string;
  group_label: string;
  virtual: boolean;
}

export const physicalInputId = (deviceId: string, index: number) => `in:${deviceId}:${index}`;
export const physicalOutputId = (deviceId: string, index: number) => `out:${deviceId}:${index}`;
export const virtualInputId = (id: string, index: number) => `vin:${id}:${index}`;
export const virtualOutputId = (id: string, index: number) => `vout:${id}:${index}`;

export function sanitizeId(raw: string): string {
  const out = raw
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "_")
    .replace(/^_+|_+$/g, "");
  return out || "virtual";
}

function pushPhysical(
  out: ChannelInfo[],
  device: AudioDevice,
  side: ChannelSide,
  index: number,
  total: number,
  overrides: Record<string, string>,
) {
  const input = side === "source";
  const id = input ? physicalInputId(device.id, index) : physicalOutputId(device.id, index);
  const prefix = input ? "In" : "Out";
  const defaultName = `${device.name} · ${prefix} ${index + 1}`;
  const name = overrides[id]?.trim() ? overrides[id] : defaultName;
  const paired = index % 2 === 0 ? index + 1 : index - 1;
  out.push({
    id,
    name,
    default_name: defaultName,
    side,
    kind: input ? "physical_input" : "physical_output",
    device_id: device.id,
    device_name: device.name,
    channel_index: index,
    channel_count: total,
    paired_with: paired < total ? (input ? physicalInputId(device.id, paired) : physicalOutputId(device.id, paired)) : null,
    group_key: `${side}:${device.id}`,
    group_label: device.name,
    virtual: false,
  });
}

export function deriveChannels(config: EngineConfig, devices: AudioDevice[]): { sources: ChannelInfo[]; destinations: ChannelInfo[] } {
  const sources: ChannelInfo[] = [];
  const destinations: ChannelInfo[] = [];
  const overrides = config.channel_names ?? {};
  const find = (id: string) => devices.find((d) => d.id === id);

  for (const id of config.input_devices) {
    const d = find(id);
    if (!d) continue;
    for (let i = 0; i < d.input_channels; i++) pushPhysical(sources, d, "source", i, d.input_channels, overrides);
  }

  for (const v of config.virtual_devices.filter((v) => v.enabled)) {
    const channels = Math.max(1, Math.min(64, v.channels));
    if (v.kind === "input") {
      for (let i = 0; i < channels; i++) {
        const cid = virtualInputId(v.id, i);
        const defaultName = `${v.name} · In ${i + 1}`;
        const paired = i % 2 === 0 ? i + 1 : i - 1;
        sources.push({
          id: cid,
          name: overrides[cid]?.trim() ? overrides[cid] : defaultName,
          default_name: defaultName,
          side: "source",
          kind: "virtual_input",
          device_id: v.id,
          device_name: v.name,
          channel_index: i,
          channel_count: channels,
          paired_with: paired < channels ? virtualInputId(v.id, paired) : null,
          group_key: `source:virt:${v.id}`,
          group_label: v.name,
          virtual: true,
        });
      }
    }
  }

  for (const id of config.output_devices) {
    const d = find(id);
    if (!d) continue;
    for (let i = 0; i < d.output_channels; i++) pushPhysical(destinations, d, "destination", i, d.output_channels, overrides);
  }

  for (const v of config.virtual_devices.filter((v) => v.enabled && v.kind === "output")) {
    const channels = Math.max(1, Math.min(64, v.channels));
    for (let i = 0; i < channels; i++) {
      const cid = virtualOutputId(v.id, i);
      const defaultName = `${v.name} · Out ${i + 1}`;
      const paired = i % 2 === 0 ? i + 1 : i - 1;
      destinations.push({
        id: cid,
        name: overrides[cid]?.trim() ? overrides[cid] : defaultName,
        default_name: defaultName,
        side: "destination",
        kind: "virtual_output",
        device_id: v.id,
        device_name: v.name,
        channel_index: i,
        channel_count: channels,
        paired_with: paired < channels ? virtualOutputId(v.id, paired) : null,
        group_key: `dest:virt:${v.id}`,
        group_label: v.name,
        virtual: true,
      });
    }
  }

  return { sources, destinations };
}

/** Group consecutive channels sharing a device. */
export function groupChannels(channels: ChannelInfo[]): { key: string; label: string; virtual: boolean; channels: ChannelInfo[] }[] {
  const groups: { key: string; label: string; virtual: boolean; channels: ChannelInfo[] }[] = [];
  for (const c of channels) {
    const last = groups[groups.length - 1];
    if (last && last.key === c.group_key) {
      last.channels.push(c);
    } else {
      groups.push({ key: c.group_key, label: c.group_label, virtual: c.virtual, channels: [c] });
    }
  }
  return groups;
}

export function meterById(meters: ChannelMeter[] | undefined): Map<string, ChannelMeter> {
  const map = new Map<string, ChannelMeter>();
  for (const m of meters ?? []) map.set(m.id, m);
  return map;
}

export function virtualNodeName(id: string): string {
  return `a4l_v_${sanitizeId(id)}`;
}
