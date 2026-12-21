import {
  AlertTriangle,
  ArrowDownToLine,
  ArrowUpFromLine,
  Check,
  ChevronRight,
  CircleDot,
  Clock3,
  Cpu,
  Info,
  Minus,
  Plus,
  RefreshCw,
  Search,
  Server,
  Star,
  Trash2,
  X,
} from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { deviceIcon } from "../components/DeviceBits";
import {
  Badge,
  Button,
  EmptyState,
  IconButton,
  InfoBanner,
  Panel,
  PanelHeader,
  SelectInput,
  TextInput,
  type Tone,
} from "../components/ui";
import {
  addDevice,
  candidatesFor,
  deviceKindGlyph,
  findDevice,
  fmtClockDomain,
  removeDevice,
  selectedDevices,
  setPrimary,
  switchBackend,
} from "../lib/configOps";
import {
  backendLabel,
  cls,
  fmtRate,
  formatLabel,
  kindLabel,
  statusLabel,
} from "../lib/format";
import { hasPendingChanges, useApp } from "../lib/store";
import type { AudioDevice, Backend, DeviceKind } from "../lib/types";

const KIND_FILTERS: { value: "all" | DeviceKind; label: string }[] = [
  { value: "all", label: "All" },
  { value: "usb", label: "USB" },
  { value: "professional", label: "Pro" },
  { value: "onboard", label: "Onboard" },
  { value: "hdmi", label: "HDMI" },
  { value: "bluetooth", label: "Bluetooth" },
  { value: "virtual", label: "Virtual" },
  { value: "other", label: "Other" },
];

const BACKENDS: Backend[] = ["pipewire", "alsa", "jack"];

function kindTone(kind: DeviceKind): Tone {
  switch (kind) {
    case "usb":
      return "azure";
    case "professional":
      return "violet";
    case "onboard":
      return "slate";
    case "hdmi":
      return "cyan";
    case "bluetooth":
      return "cyan";
    case "virtual":
      return "violet";
    default:
      return "slate";
  }
}

function statusTone(status: AudioDevice["status"]): Tone {
  switch (status) {
    case "available":
      return "mint";
    case "busy":
      return "amber";
    default:
      return "rose";
  }
}

function chainSummary(device: AudioDevice, role: "input" | "output"): string {
  const ch = role === "input" ? device.input_channels : device.output_channels;
  const rates = role === "input" ? device.input_sample_rates : device.output_sample_rates;
  const rateText = rates.length ? rates.map((r) => `${r / 1000}k`).join(" / ") : "no rates";
  return `${ch} ch · ${rateText}`;
}

export function Devices() {
  const store = useApp();
  const { devices, draft, telemetry, setDraft, addToast, refreshDevices, busy } = store;
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [search, setSearch] = useState("");
  const [kindFilter, setKindFilter] = useState<"all" | DeviceKind>("all");

  useEffect(() => {
    if (selectedId && devices.devices.some((d) => d.id === selectedId)) return;
    const first = draft.output_devices[0] ?? draft.input_devices[0] ?? devices.devices[0]?.id ?? null;
    setSelectedId(first);
  }, [devices.devices, draft.output_devices, draft.input_devices, selectedId]);

  const selected = selectedId ? findDevice(devices, selectedId) : undefined;
  const dirty = hasPendingChanges(store);

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    return devices.devices.filter((d) => {
      if (kindFilter !== "all" && d.kind !== kindFilter) return false;
      if (!q) return true;
      return [d.name, d.manufacturer ?? "", d.connection, d.id, d.description, kindLabel(d.kind)].join(" ").toLowerCase().includes(q);
    });
  }, [devices.devices, search, kindFilter]);

  const validation = store.draftValidation;
  const relevantIssues = validation?.issues.filter((i) => i.code.startsWith("missing_") || i.code.includes("device") || i.code.includes("backend") || i.code === "async_clock_aggregation" || i.code === "async_aggregation_disabled" || i.code === "drift_compensation_required" || i.code === "jack_single_device") ?? [];

  const chooseBackend = (backend: Backend) => {
    if (backend === draft.backend) return;
    const info = devices.backends.find((b) => b.backend === backend);
    if (info && !info.available) {
      addToast("error", `${backendLabel(backend)} is not available on this system.`);
      return;
    }
    const next = switchBackend(draft, backend, devices);
    setDraft(() => next);
    if (draft.backend === "pipewire" && backend !== "pipewire" && draft.virtual_devices.length > 0) {
      addToast("info", "Virtual devices were removed because they are PipeWire nodes. They can be added again from Virtual Devices when you return to PipeWire.");
    }
  };

  const assign = (device: AudioDevice, role: "input" | "output", primary: boolean) => {
    const info = devices.backends.find((b) => b.backend === device.backend);
    if (info && !info.available) {
      addToast("error", `${backendLabel(device.backend)} is not available.`);
      return;
    }
    setDraft((cur) => {
      let next = cur;
      if (next.backend !== device.backend) {
        next = switchBackend(next, device.backend, devices);
        if (cur.backend === "pipewire" && device.backend !== "pipewire" && cur.virtual_devices.length > 0) {
          addToast("info", "Virtual devices were removed because they are PipeWire nodes.");
        }
      }
      if (role === "input") {
        next.input_devices = primary ? setPrimary(next.input_devices, device.id) : addDevice(next.input_devices, device.id);
      } else {
        next.output_devices = primary ? setPrimary(next.output_devices, device.id) : addDevice(next.output_devices, device.id);
      }
      return next;
    });
    addToast("info", `${device.name} ${primary ? "set as primary" : "added to the"} ${role}${primary ? "" : " chain"}. Changes are pending until applied.`);
  };

  const unassign = (deviceId: string, role: "input" | "output") => {
    setDraft((cur) => {
      const next = JSON.parse(JSON.stringify(cur));
      if (role === "input") next.input_devices = removeDevice(next.input_devices, deviceId);
      else next.output_devices = removeDevice(next.output_devices, deviceId);
      const prefix = role === "input" ? `in:${deviceId}:` : `out:${deviceId}:`;
      next.routing.connections = next.routing.connections.filter((c: { source: string; destination: string }) => !c.source.startsWith(prefix) && !c.destination.startsWith(prefix));
      for (const k of Object.keys(next.channel_names)) {
        if (k.startsWith(prefix)) delete next.channel_names[k];
      }
      return next;
    });
  };

  const addFromSelect = (role: "input" | "output", id: string) => {
    if (!id) return;
    const dev = findDevice(devices, id);
    if (!dev) return;
    setDraft((cur) => {
      const next = JSON.parse(JSON.stringify(cur));
      if (role === "input") next.input_devices = addDevice(next.input_devices, id);
      else next.output_devices = addDevice(next.output_devices, id);
      return next;
    });
  };

  const inputCandidates = candidatesFor(devices, draft.backend, "input");
  const outputCandidates = candidatesFor(devices, draft.backend, "output");

  return (
    <div className="mx-auto max-w-[1500px] space-y-5 fade-in">
      {/* Assignment panel */}
      <Panel className="p-5">
        <PanelHeader
          eyebrow="Routing endpoints"
          title="Primary & Aggregated Devices"
          subtitle="Choose the hardware that carries audio. The first input and output are the primary devices; additional devices are aggregated and need matching sample rates plus clock drift handling."
          icon={Cpu}
          actions={
            <>
              {dirty ? <Badge tone="amber">Pending changes</Badge> : null}
              <Button variant="secondary" size="sm" icon={RefreshCw} loading={busy === "Refreshing devices…"} onClick={() => void refreshDevices()}>
                Refresh Hardware
              </Button>
            </>
          }
        />

        <div className="mt-5 grid grid-cols-1 gap-4 xl:grid-cols-3">
          {/* Backend selector */}
          <div className="rounded-2xl border border-line/70 bg-[#080d15]/55 p-3.5">
            <div className="mb-3 flex items-center justify-between">
              <span className="eyebrow text-[10px] text-mist">Preferred backend</span>
              <Badge tone="azure">{backendLabel(draft.backend)}</Badge>
            </div>
            <div className="space-y-2">
              {BACKENDS.map((b) => {
                const info = devices.backends.find((x) => x.backend === b);
                const available = info?.available ?? false;
                const active = draft.backend === b;
                const Icon = b === "pipewire" ? Server : b === "alsa" ? Cpu : CircleDot;
                return (
                  <button
                    key={b}
                    disabled={!available}
                    onClick={() => chooseBackend(b)}
                    className={cls(
                      "flex w-full items-start gap-3 rounded-xl border px-3 py-2.5 text-left transition focus-ring disabled:opacity-45 disabled:pointer-events-none",
                      active
                        ? "border-[#3f66a8]/80 bg-gradient-to-r from-[#14284b] to-[#0c1628] shadow-[0_0_26px_-14px_rgba(79,141,255,0.9)]"
                        : "border-line/70 bg-panel/40 hover:border-line2 hover:bg-panel3/50",
                    )}
                  >
                    <span className={cls("mt-0.5 grid h-7 w-7 shrink-0 place-items-center rounded-lg border", active ? "border-[#3f66a8]/60 bg-[#17305a]/70 text-azure2" : "border-line2/60 bg-panel3/60 text-fog")}>
                      <Icon size={14} />
                    </span>
                    <span className="min-w-0 flex-1">
                      <span className="flex items-center gap-2">
                        <span className={cls("text-[12.5px] font-semibold", active ? "text-snow" : "text-mist")}>{backendLabel(b)}</span>
                        {available ? <span className="h-1.5 w-1.5 rounded-full bg-mint" /> : <span className="h-1.5 w-1.5 rounded-full bg-fog/40" />}
                        {active ? <Check size={13} className="ml-auto text-azure2" /> : null}
                      </span>
                      <span className="mt-1 block text-[11px] leading-snug text-fog">{info?.summary ?? "Backend status unavailable"}</span>
                    </span>
                  </button>
                );
              })}
            </div>
            <p className="mt-3 text-[11px] leading-relaxed text-fog">
              Switching backend resets the selected devices to the new backend's defaults. Virtual devices are PipeWire-only.
            </p>
          </div>

          {/* Input chain */}
          <ChainColumn
            title="Input chain"
            icon={ArrowDownToLine}
            accent="mint"
            role="input"
            ids={draft.input_devices}
            candidates={inputCandidates}
            devices={devices}
            onMakePrimary={(id) => assign(findDevice(devices, id)!, "input", true)}
            onRemove={(id) => unassign(id, "input")}
            onAdd={(id) => addFromSelect("input", id)}
            onOpen={(id) => setSelectedId(id)}
            emptyHint="No physical inputs selected. You can still route virtual inputs or add a device."
          />

          {/* Output chain */}
          <ChainColumn
            title="Output chain"
            icon={ArrowUpFromLine}
            accent="azure"
            role="output"
            ids={draft.output_devices}
            candidates={outputCandidates}
            devices={devices}
            onMakePrimary={(id) => assign(findDevice(devices, id)!, "output", true)}
            onRemove={(id) => unassign(id, "output")}
            onAdd={(id) => addFromSelect("output", id)}
            onOpen={(id) => setSelectedId(id)}
            emptyHint="No physical outputs selected. Virtual outputs and input-only capture are still possible."
          />
        </div>

        {relevantIssues.length > 0 ? (
          <div className="mt-4 flex flex-wrap gap-2">
            {relevantIssues.slice(0, 4).map((i, idx) => (
              <span
                key={`${i.code}-${i.device_id ?? idx}`}
                className={cls(
                  "inline-flex max-w-full items-center gap-1.5 rounded-lg border px-2.5 py-1.5 text-[11px] leading-snug",
                  i.severity === "error"
                    ? "border-[#74283a]/60 bg-[#2e1019]/70 text-[#ffb3c2]"
                    : i.severity === "warning"
                      ? "border-[#6b4b1b]/60 bg-[#2c200d]/70 text-[#ffd08a]"
                      : "border-[#274b85]/60 bg-[#0e1e38]/70 text-[#a9c8ff]",
                )}
              >
                {i.severity === "error" ? <AlertTriangle size={12} className="shrink-0" /> : i.severity === "warning" ? <AlertTriangle size={12} className="shrink-0" /> : <Info size={12} className="shrink-0" />}
                <span className="truncate">{i.message}</span>
              </span>
            ))}
          </div>
        ) : null}
      </Panel>

      {/* Device list + inspector */}
      <div className="grid grid-cols-12 gap-5">
        <Panel className="col-span-12 p-5 lg:col-span-7">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <PanelHeader eyebrow={`${devices.devices.length} discovered`} title="Hardware Devices" icon={Search} className="min-w-0" />
            <div className="flex items-center gap-2">
              <div className="relative">
                <Search size={14} className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-fog" />
                <TextInput value={search} onChange={(e) => setSearch(e.target.value)} placeholder="Search devices…" className="w-[210px] pl-8" />
              </div>
            </div>
          </div>
          <div className="mt-4 flex flex-wrap gap-1.5">
            {KIND_FILTERS.map((f) => (
              <button
                key={f.value}
                onClick={() => setKindFilter(f.value)}
                className={cls(
                  "rounded-lg border px-2.5 py-1 text-[11px] font-medium transition focus-ring",
                  kindFilter === f.value ? "border-[#3f66a8]/70 bg-[#14284b] text-snow" : "border-line/70 bg-panel/50 text-fog hover:border-line2 hover:text-mist",
                )}
              >
                {f.label}
              </button>
            ))}
          </div>

          <div className="mt-4 max-h-[640px] space-y-2 overflow-y-auto pr-1">
            {filtered.length === 0 ? (
              <EmptyState
                icon={Search}
                title="No devices match"
                description={devices.devices.length === 0 ? "No audio hardware was discovered. Check PipeWire, ALSA and JACK and refresh the hardware list." : "Try a different search term or filter."}
                action={
                  <Button variant="secondary" size="sm" icon={RefreshCw} onClick={() => void refreshDevices()} loading={busy === "Refreshing devices…"}>
                    Refresh hardware
                  </Button>
                }
              />
            ) : (
              filtered.map((d) => (
                <DeviceCard
                  key={d.id}
                  device={d}
                  selected={selectedId === d.id}
                  draft={draft}
                  onSelect={() => setSelectedId(d.id)}
                />
              ))
            )}
          </div>
        </Panel>

        {/* Inspector */}
        <div className="col-span-12 lg:col-span-5">
          <div className="sticky top-0 space-y-4">
            {selected ? (
              <DeviceInspector
                device={selected}
                draft={draft}
                onAssign={assign}
                onRemove={unassign}
                onSwitchBackend={chooseBackend}
              />
            ) : (
              <EmptyState icon={Cpu} title="Select a device" description="Choose a device from the list to inspect its real capabilities and assign it to the input or output chain." className="bg-panel" />
            )}
            <div className="grid grid-cols-3 gap-3">
              {devices.backends.map((b) => (
                <div key={b.backend} className="panel-flat px-3 py-2.5">
                  <div className="flex items-center gap-1.5">
                    <span className={cls("h-1.5 w-1.5 rounded-full", b.available ? "bg-mint" : "bg-fog/40")} />
                    <span className="text-[11.5px] font-medium text-mist">{backendLabel(b.backend)}</span>
                  </div>
                  <div className="mono mt-1 text-[10px] text-fog">{b.version ?? (b.available ? "available" : "unavailable")}</div>
                </div>
              ))}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}

function ChainColumn({
  title,
  icon: Icon,
  accent,
  role,
  ids,
  candidates,
  devices,
  onMakePrimary,
  onRemove,
  onAdd,
  onOpen,
  emptyHint,
}: {
  title: string;
  icon: React.ElementType;
  accent: "mint" | "azure";
  role: "input" | "output";
  ids: string[];
  candidates: AudioDevice[];
  devices: ReturnType<typeof useApp.getState>["devices"];
  onMakePrimary: (id: string) => void;
  onRemove: (id: string) => void;
  onAdd: (id: string) => void;
  onOpen: (id: string) => void;
  emptyHint: string;
}) {
  const availableToAdd = candidates.filter((c) => !ids.includes(c.id));
  const [pick, setPick] = useState("");
  useEffect(() => {
    if (pick && availableToAdd.some((c) => c.id === pick)) return;
    setPick(availableToAdd[0]?.id ?? "");
  }, [availableToAdd, pick]);
  const accentClasses = accent === "mint" ? "border-[#1a5b49]/50 bg-[#0a2a22]/60 text-mint" : "border-[#274b85]/60 bg-[#10203a]/70 text-azure2";
  return (
    <div className="flex flex-col rounded-2xl border border-line/70 bg-[#080d15]/55 p-3.5">
      <div className="mb-3 flex items-center justify-between">
        <div className="flex items-center gap-2">
          <span className={cls("grid h-6 w-6 place-items-center rounded-md border", accentClasses)}>
            <Icon size={13} />
          </span>
          <span className="eyebrow text-[10px] text-mist">{title}</span>
        </div>
        <Badge tone={ids.length > 1 ? "cyan" : "slate"}>{ids.length === 0 ? "None" : ids.length > 1 ? `${ids.length} aggregated` : "1 device"}</Badge>
      </div>

      <div className="flex-1 space-y-2">
        {ids.length === 0 ? <div className="rounded-xl border border-dashed border-line2/70 px-3 py-4 text-center text-[11.5px] leading-relaxed text-fog">{emptyHint}</div> : null}
        {ids.map((id, index) => {
          const d = findDevice(devices, id);
          const Icon = d ? deviceIcon(d.kind) : Cpu;
          return (
            <div key={id} className={cls("rounded-xl border px-3 py-2.5 transition", index === 0 ? "border-[#31518a]/60 bg-[#0d1a30]/70" : "border-line/70 bg-panel/50")}>
              <div className="flex items-center gap-2.5">
                <span className="grid h-8 w-8 shrink-0 place-items-center rounded-lg border border-line2/60 bg-panel3/70 text-mist">
                  <Icon size={15} />
                </span>
                <button onClick={() => onOpen(id)} className="min-w-0 flex-1 text-left focus-ring rounded">
                  <div className="flex items-center gap-2">
                    <span className="truncate text-[12.5px] font-medium text-snow">{d?.name ?? id}</span>
                    {index === 0 ? <Badge tone={accent === "mint" ? "mint" : "azure"}>Primary</Badge> : <Badge tone="cyan">Aggregated</Badge>}
                  </div>
                  <div className="mt-0.5 truncate text-[11px] text-fog">
                    {d ? `${d.connection} · ${chainSummary(d, role)}` : "Device is not connected"}
                  </div>
                </button>
                <div className="flex shrink-0 items-center gap-1">
                  {index > 0 ? (
                    <IconButton icon={Star} label="Make primary" size="sm" variant="ghost" onClick={() => onMakePrimary(id)} />
                  ) : null}
                  <IconButton icon={X} label="Remove from chain" size="sm" variant="ghost" onClick={() => onRemove(id)} />
                </div>
              </div>
              {d && index > 0 ? (
                <div className="mt-2 flex items-center gap-2 text-[10.5px] text-fog">
                  <Clock3 size={11} />
                  <span className="mono">{fmtClockDomain(d.clock_domain)}</span>
                  <span className="text-fog/40">·</span>
                  <span className="truncate">{d.clock_domain === (role === "input" ? findDevice(devices, ids[0])?.clock_domain : findDevice(devices, ids[0])?.clock_domain) ? "shares the primary clock" : "independent hardware clock — needs resampling"}</span>
                </div>
              ) : null}
            </div>
          );
        })}
      </div>

      <div className="mt-3 flex items-center gap-2 border-t border-line/60 pt-3">
        <SelectInput value={pick} onChange={(e) => setPick(e.target.value)} disabled={availableToAdd.length === 0} className="h-8 min-w-0 flex-1 text-[12px]">
          {availableToAdd.length === 0 ? <option value="">{candidates.length === 0 ? "No compatible devices" : "All compatible devices selected"}</option> : null}
          {availableToAdd.map((c) => (
            <option key={c.id} value={c.id}>
              {c.name} · {role === "input" ? c.input_channels : c.output_channels} ch
            </option>
          ))}
        </SelectInput>
        <Button
          variant="secondary"
          size="sm"
          icon={Plus}
          disabled={!pick || availableToAdd.length === 0}
          onClick={() => {
            if (pick) {
              onAdd(pick);
              setPick("");
            }
          }}
        >
          {ids.length === 0 ? "Set" : "Aggregate"}
        </Button>
      </div>
    </div>
  );
}

function DeviceCard({
  device: d,
  selected,
  draft,
  onSelect,
}: {
  device: AudioDevice;
  selected: boolean;
  draft: ReturnType<typeof useApp.getState>["draft"];
  onSelect: () => void;
}) {
  const Icon = deviceIcon(d.kind);
  const inIdx = draft.input_devices.indexOf(d.id);
  const outIdx = draft.output_devices.indexOf(d.id);
  const tone = kindTone(d.kind);
  const toneRing: Record<string, string> = {
    azure: "border-[#274b85]/60 bg-[#10203a]/70 text-azure2",
    violet: "border-[#4c3880]/60 bg-[#1c1433]/70 text-violet",
    cyan: "border-[#1a5169]/60 bg-[#0a2230]/70 text-cyanish",
    slate: "border-line2/70 bg-panel3/70 text-mist",
  };
  return (
    <button
      onClick={onSelect}
      className={cls(
        "group flex w-full items-center gap-3.5 rounded-2xl border px-3.5 py-3 text-left transition-all duration-150 focus-ring",
        selected
          ? "border-[#4b78c7]/70 bg-gradient-to-r from-[#12233f] to-[#0c1422] shadow-[0_0_34px_-18px_rgba(79,141,255,0.9),inset_0_1px_0_rgba(255,255,255,0.05)]"
          : "border-line/70 bg-[#090e16]/60 hover:border-line2 hover:bg-[#0d1520]/80",
      )}
    >
      <div className={cls("grid h-11 w-11 shrink-0 place-items-center rounded-xl border", toneRing[tone] ?? toneRing.slate)}>
        <Icon size={19} strokeWidth={1.9} />
      </div>
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-center gap-2">
          <span className="truncate text-[13px] font-semibold text-snow">{d.name}</span>
          {d.is_default ? (
            <span title="System default device" className="inline-flex items-center gap-0.5 text-[10px] font-medium text-azure2">
              <Star size={10} fill="currentColor" /> Default
            </span>
          ) : null}
        </div>
        <div className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-0.5 text-[11px] text-fog">
          <span>{d.manufacturer ?? d.connection}</span>
          <span className="text-fog/35">·</span>
          <span>{backendLabel(d.backend)}</span>
          <span className="text-fog/35">·</span>
          <span className="mono">{d.connection}</span>
        </div>
        <div className="mt-2 flex flex-wrap items-center gap-1.5">
          <Badge tone="mint">In {d.input_channels}</Badge>
          <Badge tone="azure">Out {d.output_channels}</Badge>
          <Badge tone="slate">{deviceKindGlyph(d.kind)}</Badge>
          {d.sample_rates.length > 0 ? (
            <span className="mono ml-0.5 text-[10px] text-fog/80">
              {d.sample_rates.map((r) => (r % 1000 === 0 ? `${r / 1000}k` : `${(r / 1000).toFixed(1)}k`)).join(" · ")}
            </span>
          ) : null}
        </div>
      </div>
      <div className="flex shrink-0 flex-col items-end gap-1.5">
        <Badge tone={statusTone(d.status)} dot>
          {statusLabel(d.status)}
        </Badge>
        <div className="flex flex-wrap justify-end gap-1">
          {inIdx === 0 ? <Badge tone="mint">IN · Primary</Badge> : inIdx > 0 ? <Badge tone="cyan">IN · Agg</Badge> : null}
          {outIdx === 0 ? <Badge tone="azure">OUT · Primary</Badge> : outIdx > 0 ? <Badge tone="cyan">OUT · Agg</Badge> : null}
        </div>
        <ChevronRight size={14} className={cls("mt-1 transition", selected ? "text-azure2" : "text-fog/35 group-hover:text-fog")} />
      </div>
    </button>
  );
}

function DeviceInspector({
  device: d,
  draft,
  onAssign,
  onRemove,
  onSwitchBackend,
}: {
  device: AudioDevice;
  draft: ReturnType<typeof useApp.getState>["draft"];
  onAssign: (device: AudioDevice, role: "input" | "output", primary: boolean) => void;
  onRemove: (id: string, role: "input" | "output") => void;
  onSwitchBackend: (b: Backend) => void;
}) {
  const Icon = deviceIcon(d.kind);
  const inIdx = draft.input_devices.indexOf(d.id);
  const outIdx = draft.output_devices.indexOf(d.id);
  const inList = inIdx >= 0;
  const outList = outIdx >= 0;
  const wrongBackend = d.backend !== draft.backend;
  const inCh = d.input_channels;
  const outCh = d.output_channels;

  const capRates = (rates: number[], other: number[]) =>
    rates.map((r) => (
      <span
        key={r}
        className={cls(
          "mono rounded-md border px-2 py-1 text-[11px]",
          other.includes(r) ? "border-[#274b85]/60 bg-[#10203a]/70 text-[#a9c8ff]" : "border-line/70 bg-panel/50 text-mist",
        )}
      >
        {fmtRate(r)}
      </span>
    ));

  return (
    <Panel className="overflow-hidden">
      <div className="relative border-b border-line/70 px-5 pb-4 pt-5">
        <div className="pointer-events-none absolute -right-10 -top-14 h-36 w-36 rounded-full bg-azure/15 blur-3xl" />
        <div className="relative flex items-start gap-3.5">
          <div className="grid h-12 w-12 shrink-0 place-items-center rounded-2xl border border-[#274b85]/60 bg-[#10203a]/70 text-azure2">
            <Icon size={21} strokeWidth={1.9} />
          </div>
          <div className="min-w-0 flex-1">
            <div className="eyebrow mb-1 flex items-center gap-2">
              <span>{kindLabel(d.kind)}</span>
              <span className="text-fog/40">/</span>
              <span className="text-azure2">{backendLabel(d.backend)}</span>
            </div>
            <h2 className="truncate text-[18px] font-semibold tracking-[-0.02em] text-snow">{d.name}</h2>
            <p className="mt-1 text-[12px] leading-relaxed text-fog">{d.description}</p>
          </div>
        </div>
        <div className="relative mt-3 flex flex-wrap items-center gap-1.5">
          <Badge tone={statusTone(d.status)} dot>
            {statusLabel(d.status)}
          </Badge>
          <Badge tone="slate">{d.connection}</Badge>
          {d.duplex ? <Badge tone="mint">Full duplex</Badge> : null}
          {d.is_default ? <Badge tone="azure">System default</Badge> : null}
          {wrongBackend ? <Badge tone="amber">Other backend</Badge> : null}
        </div>
      </div>

      <div className="space-y-4 px-5 py-4">
        {wrongBackend ? (
          <InfoBanner
            tone="amber"
            icon={AlertTriangle}
            title={`${backendLabel(d.backend)} device`}
            action={
              <Button variant="secondary" size="sm" onClick={() => onSwitchBackend(d.backend)}>
                Switch backend
              </Button>
            }
          >
            This device belongs to the {backendLabel(d.backend)} backend while the configuration currently uses {backendLabel(draft.backend)}. Switch the backend to assign it.
          </InfoBanner>
        ) : null}
        {d.status !== "available" && d.status_detail ? (
          <InfoBanner tone={d.status === "busy" ? "amber" : "rose"} icon={Info} title={statusLabel(d.status)}>
            {d.status_detail}
          </InfoBanner>
        ) : null}
        {!wrongBackend && d.backend === "pipewire" && (inCh === 0 || outCh === 0) ? (
          <InfoBanner
            tone="azure"
            icon={Info}
            title={inCh === 0 ? "PipeWire exposes no capture node for this card" : "PipeWire exposes no playback node for this card"}
          >
            PipeWire creates source and sink nodes from the card's active WirePlumber profile. This card is currently {inCh > 0 ? "capture-only" : "playback-only"} in PipeWire, so it cannot be chosen as an {inCh === 0 ? "input" : "output"} device on the PipeWire backend. Change the card profile in PipeWire (for example in pavucontrol), then press Refresh Hardware, or use the ALSA Direct backend to reach the raw hardware.
          </InfoBanner>
        ) : null}

        {/* Assignment actions */}
        {!wrongBackend ? (
          <div className="grid grid-cols-2 gap-2">
            {/* Input actions */}
            {inCh > 0 ? (
              <div className="rounded-xl border border-line/70 bg-[#080d15]/55 p-2.5">
                <div className="mb-2 flex items-center justify-between">
                  <span className="eyebrow text-[9.5px] text-fog">Input path</span>
                  {inList ? <Badge tone={inIdx === 0 ? "mint" : "cyan"}>{inIdx === 0 ? "Primary" : `Aggregated #${inIdx + 1}`}</Badge> : <Badge tone="slate">Not used</Badge>}
                </div>
                <div className="flex flex-wrap gap-1.5">
                  {!inList ? (
                    <>
                      <Button variant="secondary" size="sm" icon={ArrowDownToLine} onClick={() => onAssign(d, "input", true)}>
                        Use as input
                      </Button>
                      {draft.input_devices.length > 0 ? (
                        <Button variant="ghost" size="sm" icon={Plus} onClick={() => onAssign(d, "input", false)}>
                          Aggregate
                        </Button>
                      ) : null}
                    </>
                  ) : inIdx > 0 ? (
                    <>
                      <Button variant="secondary" size="sm" icon={Star} onClick={() => onAssign(d, "input", true)}>
                        Make primary
                      </Button>
                      <Button variant="ghost" size="sm" icon={X} onClick={() => onRemove(d.id, "input")}>
                        Remove
                      </Button>
                    </>
                  ) : (
                    <Button variant="ghost" size="sm" icon={X} onClick={() => onRemove(d.id, "input")}>
                      Remove primary input
                    </Button>
                  )}
                </div>
              </div>
            ) : null}

            {/* Output actions */}
            {outCh > 0 ? (
              <div className="rounded-xl border border-line/70 bg-[#080d15]/55 p-2.5">
                <div className="mb-2 flex items-center justify-between">
                  <span className="eyebrow text-[9.5px] text-fog">Output path</span>
                  {outList ? <Badge tone={outIdx === 0 ? "azure" : "cyan"}>{outIdx === 0 ? "Primary" : `Aggregated #${outIdx + 1}`}</Badge> : <Badge tone="slate">Not used</Badge>}
                </div>
                <div className="flex flex-wrap gap-1.5">
                  {!outList ? (
                    <>
                      <Button variant="secondary" size="sm" icon={ArrowUpFromLine} onClick={() => onAssign(d, "output", true)}>
                        Use as output
                      </Button>
                      {draft.output_devices.length > 0 ? (
                        <Button variant="ghost" size="sm" icon={Plus} onClick={() => onAssign(d, "output", false)}>
                          Aggregate
                        </Button>
                      ) : null}
                    </>
                  ) : outIdx > 0 ? (
                    <>
                      <Button variant="secondary" size="sm" icon={Star} onClick={() => onAssign(d, "output", true)}>
                        Make primary
                      </Button>
                      <Button variant="ghost" size="sm" icon={X} onClick={() => onRemove(d.id, "output")}>
                        Remove
                      </Button>
                    </>
                  ) : (
                    <Button variant="ghost" size="sm" icon={X} onClick={() => onRemove(d.id, "output")}>
                      Remove primary output
                    </Button>
                  )}
                </div>
              </div>
            ) : null}
          </div>
        ) : null}

        {/* Capabilities */}
        <div>
          <div className="eyebrow mb-2 text-[9.5px]">Probed capabilities</div>
          <div className="grid grid-cols-2 gap-2 sm:grid-cols-4">
            <CapBox label="Inputs" value={inCh > 0 ? `${inCh} ch` : "—"} sub={inCh > 0 ? d.input_formats.join(" · ") || "formats n/a" : "no capture"} tone={inCh > 0 ? "text-mint" : "text-fog"} />
            <CapBox label="Outputs" value={outCh > 0 ? `${outCh} ch` : "—"} sub={outCh > 0 ? d.output_formats.join(" · ") || "formats n/a" : "no playback"} tone={outCh > 0 ? "text-azure2" : "text-fog"} />
            <CapBox label="Clock domain" value={<span className="mono text-[13px]">{fmtClockDomain(d.clock_domain)}</span>} sub={d.alsa_card !== null ? `ALSA card ${d.alsa_card}${d.alsa_device !== null ? ` · dev ${d.alsa_device}` : ""}` : backendLabel(d.backend)} />
            <CapBox
              label="Current hardware state"
              value={d.current_sample_rate ? fmtRate(d.current_sample_rate) : "Idle"}
              sub={d.current_buffer_frames ? `${d.current_buffer_frames}-frame period` : "not streaming"}
            />
          </div>
        </div>

        <div>
          <div className="mb-2 flex items-center justify-between">
            <span className="eyebrow text-[9.5px]">Sample rates</span>
            <div className="flex items-center gap-3 text-[10px] text-fog">
              <span className="inline-flex items-center gap-1"><span className="h-1.5 w-3 rounded-full bg-mint" /> input</span>
              <span className="inline-flex items-center gap-1"><span className="h-1.5 w-3 rounded-full bg-azure" /> output</span>
            </div>
          </div>
          <div className="flex flex-wrap gap-1.5">
            {inCh > 0 && d.input_sample_rates.length > 0
              ? capRates(d.input_sample_rates, d.output_sample_rates)
              : null}
            {outCh > 0
              ? d.output_sample_rates.filter((r) => !(inCh > 0 && d.input_sample_rates.includes(r))).map((r) => (
                  <span key={`o-${r}`} className="mono rounded-md border border-[#274b85]/60 bg-[#10203a]/70 px-2 py-1 text-[11px] text-[#a9c8ff]">
                    {fmtRate(r)}
                  </span>
                ))
              : null}
            {d.sample_rates.length === 0 ? <span className="text-[12px] text-fog">No sample rates reported — the device is likely owned by another server.</span> : null}
          </div>
        </div>

        <div>
          <div className="eyebrow mb-2 text-[9.5px]">Supported period sizes</div>
          <div className="flex flex-wrap gap-1.5">
            {d.buffer_sizes.length > 0 ? (
              d.buffer_sizes.map((b) => (
                <span
                  key={b}
                  className={cls(
                    "mono rounded-md border px-2 py-1 text-[11px]",
                    b === draft.buffer_frames ? "border-[#3f66a8]/70 bg-[#14284b] text-snow" : "border-line/70 bg-panel/50 text-mist",
                  )}
                >
                  {b}
                </span>
              ))
            ) : (
              <span className="text-[12px] text-fog">Not reported</span>
            )}
          </div>
          <div className="mt-1.5 text-[10.5px] text-fog">Values are probed from the hardware; unsupported sizes are never offered in Engine Settings.</div>
        </div>

        <div className="grid grid-cols-1 gap-2 text-[11.5px] sm:grid-cols-2">
          {d.manufacturer ? <MetaRow label="Manufacturer" value={d.manufacturer} /> : null}
          <MetaRow label="Device ID" value={d.id} mono />
          {d.output_node ? <MetaRow label="PipeWire sink" value={d.output_node} mono /> : null}
          {d.input_node ? <MetaRow label="PipeWire source" value={d.input_node} mono /> : null}
          {d.alsa_card !== null ? <MetaRow label="ALSA card / device" value={`card ${d.alsa_card}, device ${d.alsa_device ?? 0}`} mono /> : null}
          {d.note ? <MetaRow label="Note" value={d.note} /> : null}
        </div>

        <div className="flex items-center justify-between border-t border-line/60 pt-3 text-[10.5px] text-fog">
          <span className="truncate">Formats: {d.formats.length ? d.formats.map(formatLabel).join(" · ") : "—"}</span>
          <span className="mono shrink-0 pl-2">{d.bus_path ? d.bus_path.split("/").slice(-2).join("/") : ""}</span>
        </div>
      </div>
    </Panel>
  );
}

function CapBox({ label, value, sub, tone }: { label: string; value: React.ReactNode; sub?: string; tone?: string }) {
  return (
    <div className="rounded-xl border border-line/70 bg-[#080d15]/60 px-3 py-2.5">
      <div className="eyebrow text-[9px] text-fog/70">{label}</div>
      <div className={cls("mono mt-1.5 truncate text-[15px] font-semibold text-snow", tone)}>{value}</div>
      {sub ? <div className="mt-1 truncate text-[10.5px] text-fog">{sub}</div> : null}
    </div>
  );
}

function MetaRow({ label, value, mono }: { label: string; value: string; mono?: boolean }) {
  return (
    <div className="flex items-start gap-2 rounded-lg border border-line/50 bg-[#080d15]/40 px-2.5 py-1.5">
      <span className="shrink-0 text-fog">{label}</span>
      <span className={cls("ml-auto min-w-0 break-all text-right text-mist", mono && "mono text-[10.5px]")}>{value}</span>
    </div>
  );
}
