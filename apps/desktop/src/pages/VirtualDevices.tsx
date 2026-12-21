import {
  ArrowDownToLine,
  ArrowUpFromLine,
  Cable,
  Check,
  Copy,
  ExternalLink,
  Info,
  Pencil,
  Plus,
  Power,
  Radio,
  Server,
  Trash2,
  Waves,
} from "lucide-react";
import { useMemo, useState } from "react";
import type { LucideIcon } from "lucide-react";
import {
  Badge,
  Button,
  CodeBlock,
  CopyButton,
  EmptyState,
  Field,
  IconButton,
  InfoBanner,
  LevelMeter,
  Modal,
  Panel,
  PanelHeader,
  Segmented,
  TextInput,
  Toggle,
} from "../components/ui";
import { meterById, sanitizeId, virtualNodeName } from "../lib/channels";
import { nextVirtualId, switchBackend } from "../lib/configOps";
import { cls } from "../lib/format";
import { useApp } from "../lib/store";
import type { VirtualDevice, VirtualKind } from "../lib/types";

interface FormState {
  editingId: string | null;
  name: string;
  id: string;
  kind: VirtualKind;
  channels: number;
  idTouched: boolean;
}

const emptyForm: FormState = { editingId: null, name: "", id: "", kind: "input", channels: 2, idTouched: false };

function cleanupRoutesFor(config: ReturnType<typeof useApp.getState>["draft"], id: string) {
  const next = JSON.parse(JSON.stringify(config));
  const src = `vin:${id}:`;
  const dst = `vout:${id}:`;
  next.routing.connections = next.routing.connections.filter((c: { source: string; destination: string }) => !c.source.startsWith(src) && !c.destination.startsWith(dst));
  for (const k of Object.keys(next.channel_names)) {
    if (k.startsWith(src) || k.startsWith(dst)) delete next.channel_names[k];
  }
  return next;
}

export function VirtualDevices() {
  const store = useApp();
  const { draft, devices, telemetry: t, setDraft, addToast, setPage } = store;
  const [modalOpen, setModalOpen] = useState(false);
  const [form, setForm] = useState<FormState>(emptyForm);
  const [deleteId, setDeleteId] = useState<string | null>(null);
  const pipewireSelected = draft.backend === "pipewire";
  const running = t.status === "running";
  const inMeters = useMemo(() => meterById(t.input_meters), [t.input_meters]);
  const outMeters = useMemo(() => meterById(t.output_meters), [t.output_meters]);

  const liveNodes = useMemo(() => new Set((running ? t.streams : []).map((s) => s.node_name).filter((n): n is string => !!n)), [running, t.streams]);

  const openAdd = (kind: VirtualKind = "input") => {
    if (!pipewireSelected) return;
    setForm({ ...emptyForm, kind });
    setModalOpen(true);
  };

  const openEdit = (v: VirtualDevice) => {
    setForm({ editingId: v.id, name: v.name, id: v.id, kind: v.kind, channels: v.channels, idTouched: true });
    setModalOpen(true);
  };

  const idError = useMemo(() => {
    const id = form.id.trim();
    if (!id) return "An ID is required.";
    if (!/^[a-z0-9_-]+$/.test(id)) return "Use lowercase letters, digits, '_' or '-' only.";
    if (draft.virtual_devices.some((v) => v.id === id && v.id !== form.editingId)) return "Another virtual device already uses this ID.";
    return null;
  }, [form.id, form.editingId, draft.virtual_devices]);
  const nameError = !form.name.trim() ? "A name is required." : null;
  const formValid = !idError && !nameError;

  const submit = () => {
    if (!formValid) return;
    const id = form.id.trim();
    const name = form.name.trim();
    if (form.editingId) {
      const oldId = form.editingId;
      setDraft((cur) => {
        let next = JSON.parse(JSON.stringify(cur));
        const old = next.virtual_devices.find((v: VirtualDevice) => v.id === oldId);
        if (!old) return cur;
        if (old.kind !== form.kind) next = cleanupRoutesFor(next, oldId);
        next.virtual_devices = next.virtual_devices.map((v: VirtualDevice) =>
          v.id === oldId ? { ...v, name, kind: form.kind, channels: form.channels } : v,
        );
        return next;
      });
      addToast("info", `“${name}” updated in the draft.`);
    } else {
      setDraft((cur) => ({
        ...cur,
        virtual_devices: [...cur.virtual_devices, { id, name, kind: form.kind, channels: form.channels, enabled: true }],
      }));
      addToast("info", `“${name}” added. Apply the configuration to create its PipeWire node.`);
    }
    setModalOpen(false);
  };

  const toggleEnabled = (v: VirtualDevice) => {
    if (v.enabled) {
      setDraft((cur) => cleanupRoutesFor(cur, v.id));
      addToast("info", `“${v.name}” disabled for the draft. Its routing connections were removed.`);
    } else {
      setDraft((cur) => ({ ...cur, virtual_devices: cur.virtual_devices.map((x) => (x.id === v.id ? { ...x, enabled: true } : x)) }));
    }
  };

  const confirmDelete = () => {
    if (!deleteId) return;
    const v = draft.virtual_devices.find((x) => x.id === deleteId);
    setDraft((cur) => {
      const next = cleanupRoutesFor(cur, deleteId);
      next.virtual_devices = next.virtual_devices.filter((x: VirtualDevice) => x.id !== deleteId);
      return next;
    });
    addToast("info", `“${v?.name ?? deleteId}” removed from the draft.`);
    setDeleteId(null);
  };

  const switchToPipeWire = () => {
    const info = devices.backends.find((b) => b.backend === "pipewire");
    if (info && !info.available) {
      addToast("error", "PipeWire is not available on this system.");
      return;
    }
    setDraft((cur) => switchBackend(cur, "pipewire", devices));
    addToast("info", "Backend switched to PipeWire. Review the engine settings before applying.");
  };

  const inputs = draft.virtual_devices.filter((v) => v.kind === "input");
  const outputs = draft.virtual_devices.filter((v) => v.kind === "output");

  return (
    <div className="mx-auto max-w-[1500px] space-y-5 fade-in">
      {!pipewireSelected ? (
        <InfoBanner
          tone="amber"
          icon={Info}
          title="Virtual devices require the PipeWire backend"
          action={
            <Button variant="secondary" size="sm" icon={Server} onClick={switchToPipeWire}>
              Switch to PipeWire
            </Button>
          }
        >
          The draft currently uses {draft.backend === "alsa" ? "ALSA Direct" : "JACK"}. Virtual devices are implemented as PipeWire null-sink nodes with monitor ports; switching to PipeWire enables this page and preserves your other settings.
        </InfoBanner>
      ) : null}

      <Panel className="p-5">
        <PanelHeader
          eyebrow="Application integration"
          title="Virtual Audio Devices"
          subtitle="Create named PipeWire nodes that let any application send audio into, or receive audio from, the ASIO4LINUX routing environment — without kernel modules."
          icon={Cable}
          actions={
            <>
              <Button variant="secondary" size="sm" icon={Plus} disabled={!pipewireSelected} onClick={() => openAdd("input")}>
                Virtual Input
              </Button>
              <Button variant="primary" size="sm" icon={Plus} disabled={!pipewireSelected} onClick={() => openAdd("output")}>
                Virtual Output
              </Button>
            </>
          }
        />
        <div className="mt-4 grid grid-cols-1 gap-3 md:grid-cols-3">
          <StepCard n="01" title="Create & apply" text="Each virtual device becomes a PipeWire null sink named a4l_v_<id> when the engine starts with the PipeWire backend." />
          <StepCard n="02" title="Applications connect" text="Apps pick “ASIO4LINUX Virtual Input/Output: <name>” as their output or input device in PipeWire or PulseAudio-compatible settings." />
          <StepCard n="03" title="Route in the matrix" text="Virtual inputs appear as violet source rows, virtual outputs as cyan destination columns. Connect them to hardware or to each other for loopback." />
        </div>
      </Panel>

      {draft.virtual_devices.length === 0 ? (
        <Panel className="p-6">
          <EmptyState
            icon={Radio}
            title="No virtual devices yet"
            description="Virtual Inputs let applications (browsers, DAWs, media players) play into ASIO4LINUX. Virtual Outputs let them record the routed mix. Both are created as PipeWire nodes only while the engine is running."
            action={
              <div className="flex flex-wrap justify-center gap-2">
                <Button variant="primary" icon={Plus} disabled={!pipewireSelected} onClick={() => openAdd("input")}>
                  Create Virtual Input
                </Button>
                <Button variant="secondary" icon={Plus} disabled={!pipewireSelected} onClick={() => openAdd("output")}>
                  Create Virtual Output
                </Button>
              </div>
            }
          />
        </Panel>
      ) : (
        <div className="space-y-5">
          <DeviceSection
            title="Virtual Inputs"
            subtitle="Applications send audio into ASIO4LINUX through these nodes. The engine captures their monitor ports as routing sources."
            icon={ArrowDownToLine}
            accent="violet"
            devices={inputs}
            draft={draft}
            liveNodes={liveNodes}
            running={running}
            meters={inMeters}
            onAdd={() => openAdd("input")}
            addLabel="Add Virtual Input"
            addDisabled={!pipewireSelected}
            onEdit={openEdit}
            onDelete={(id) => setDeleteId(id)}
            onToggle={toggleEnabled}
          />
          <DeviceSection
            title="Virtual Outputs"
            subtitle="The engine plays routed audio into these nodes. Applications capture from them (or their monitor source) like any recording device."
            icon={ArrowUpFromLine}
            accent="cyan"
            devices={outputs}
            draft={draft}
            liveNodes={liveNodes}
            running={running}
            meters={outMeters}
            onAdd={() => openAdd("output")}
            addLabel="Add Virtual Output"
            addDisabled={!pipewireSelected}
            onEdit={openEdit}
            onDelete={(id) => setDeleteId(id)}
            onToggle={toggleEnabled}
          />
        </div>
      )}

      {/* Integration help */}
      <div className="grid grid-cols-1 gap-5 lg:grid-cols-2">
        <Panel className="p-5">
          <PanelHeader eyebrow="JACK-compatible applications" title="PipeWire & JACK Integration" icon={Waves} />
          <div className="mt-3 space-y-3 text-[12.5px] leading-relaxed text-mist">
            <p>
              PipeWire exposes its graph through the JACK API, so JACK-compatible applications can see and connect to ASIO4LINUX virtual nodes. Use a patchbay such as qpwgraph, or link ports from a terminal:
            </p>
            <CodeBlock>{`pw-link --output\npw-link --input\npw-link "MyJACKApp:out_1" "a4l_v_<id>:input_FL"`}</CodeBlock>
            <p className="text-fog">
              Port names depend on the application and channel layout; inspect them with <span className="mono text-mist">pw-link -o -I</span> and <span className="mono text-mist">pw-link -i -I</span> first. The JACK backend itself registers its own <span className="mono text-mist">asio4linux</span> client ports on the system graph.
            </p>
          </div>
        </Panel>
        <Panel className="p-5">
          <PanelHeader eyebrow="How it is built" title="PipeWire Nodes, Not Kernel Drivers" icon={Server} />
          <div className="mt-3 space-y-2.5 text-[12.5px] leading-relaxed text-mist">
            <p>
              Every virtual device is a PipeWire <span className="mono text-mist">support.null-audio-sink</span> adapter node with monitor ports and <span className="mono text-mist">object.linger=true</span>. No kernel module, root privilege or system-wide PipeWire configuration is required.
            </p>
            <div className="grid grid-cols-2 gap-2 pt-1 text-[11.5px]">
              <div className="rounded-xl border border-line/70 bg-[#080d15]/55 px-3 py-2.5">
                <div className="eyebrow text-[9px] text-fog/70">Virtual Input node</div>
                <div className="mt-1.5 text-mist">Apps play → sink monitor → engine captures → matrix</div>
              </div>
              <div className="rounded-xl border border-line/70 bg-[#080d15]/55 px-3 py-2.5">
                <div className="eyebrow text-[9px] text-fog/70">Virtual Output node</div>
                <div className="mt-1.5 text-mist">Matrix → engine plays → sink → apps capture</div>
              </div>
            </div>
            <p className="text-fog">
              Nodes are created when the engine starts and destroyed when it stops. If the daemon crashes, stale <span className="mono">a4l_v_*</span> nodes are removed automatically on the next start.
            </p>
          </div>
        </Panel>
      </div>

      {/* Add / edit modal */}
      <Modal
        open={modalOpen}
        onClose={() => setModalOpen(false)}
        title={form.editingId ? "Edit virtual device" : "Create virtual device"}
        subtitle="Changes are written to the draft configuration. Apply them to create or update the PipeWire node and start using it."
        icon={form.kind === "input" ? ArrowDownToLine : ArrowUpFromLine}
        size="md"
        footer={
          <>
            <Button variant="ghost" onClick={() => setModalOpen(false)}>Cancel</Button>
            <Button variant="primary" icon={form.editingId ? Check : Plus} disabled={!formValid} onClick={submit}>
              {form.editingId ? "Save changes" : "Add to configuration"}
            </Button>
          </>
        }
      >
        <div className="space-y-4">
          <Field label="Device type">
            <Segmented
              value={form.kind}
              onChange={(kind) => setForm((f) => ({ ...f, kind }))}
              options={[
                { value: "input", label: "Virtual Input · apps → engine" },
                { value: "output", label: "Virtual Output · engine → apps" },
              ]}
            />
          </Field>
          <Field label="Name" hint="Shown to applications as “ASIO4LINUX Virtual Input/Output: <name>”.">
            <TextInput
              value={form.name}
              autoFocus
              placeholder={form.kind === "input" ? "e.g. Browser Playback" : "e.g. Studio Recording"}
              onChange={(e) => {
                const name = e.target.value;
                setForm((f) => ({
                  ...f,
                  name,
                  id: f.editingId ? f.id : f.idTouched ? f.id : name ? sanitizeId(name) || "virtual" : "",
                }));
              }}
            />
          </Field>
          <Field
            label="Identifier"
            hint={
              idError && form.id
                ? idError
                : `PipeWire node name: ${virtualNodeName(form.id || "…")}. ${form.editingId ? "The identifier cannot be changed after creation." : "Lowercase letters, digits, '_' and '-'."}`
            }
          >
            <div className={cls("flex items-center rounded-[10px] border bg-[#080d15] transition", idError && form.id ? "border-[#74283a]/80" : "border-line2/80")}>
              <span className="mono select-none border-r border-line/70 px-3 py-2 text-[12px] text-fog">a4l_v_</span>
              <input
                value={form.id}
                disabled={!!form.editingId}
                placeholder="descriptive_id"
                onChange={(e) => setForm((f) => ({ ...f, id: e.target.value.toLowerCase().replace(/[^a-z0-9_-]/g, "_"), idTouched: true }))}
                className="mono h-9 min-w-0 flex-1 bg-transparent px-3 text-[12.5px] text-snow outline-none placeholder:text-fog/40 disabled:opacity-60"
              />
            </div>
          </Field>
          <Field label="Channels" hint="1 = mono, 2 = stereo, up to 8 channels. Most applications expect stereo (2).">
            <div className="grid grid-cols-8 gap-1.5">
              {[1, 2, 3, 4, 5, 6, 7, 8].map((n) => (
                <button
                  key={n}
                  onClick={() => setForm((f) => ({ ...f, channels: n }))}
                  className={cls(
                    "mono h-9 rounded-lg border text-[12.5px] font-medium transition focus-ring",
                    form.channels === n
                      ? "border-[#4b78c7]/80 bg-gradient-to-b from-[#1a335f] to-[#0f1e38] text-snow shadow-[0_0_20px_-10px_rgba(79,141,255,0.9)]"
                      : "border-line/70 bg-[#080d15]/55 text-fog hover:border-line2 hover:text-snow",
                  )}
                >
                  {n}
                </button>
              ))}
            </div>
          </Field>
          {form.kind === "input" ? (
            <InfoBanner tone="violet" icon={ArrowDownToLine}>
              Applications will play <em>into</em> this node. In the Routing Matrix it appears under Sources as violet rows (prefix <span className="mono">vin:</span>), ready to be sent to physical or virtual outputs.
            </InfoBanner>
          ) : (
            <InfoBanner tone="cyan" icon={ArrowUpFromLine}>
              The engine will play routed audio <em>into</em> this node. Applications record from it or its monitor. In the Routing Matrix it appears under Destinations as cyan columns (prefix <span className="mono">vout:</span>).
            </InfoBanner>
          )}
          {form.editingId && form.kind !== draft.virtual_devices.find((v) => v.id === form.editingId)?.kind ? (
            <InfoBanner tone="amber" icon={Info}>
              Changing the device type changes its channel direction. Existing routes and channel names for this device will be removed from the draft.
            </InfoBanner>
          ) : null}
        </div>
      </Modal>

      {/* Delete confirm */}
      <Modal
        open={deleteId !== null}
        onClose={() => setDeleteId(null)}
        title="Delete virtual device?"
        subtitle="Its routes and custom channel names are removed from the draft. Existing applications using the node will lose their connection when the draft is applied."
        icon={Trash2}
        size="sm"
        footer={
          <>
            <Button variant="ghost" onClick={() => setDeleteId(null)}>Cancel</Button>
            <Button variant="danger" icon={Trash2} onClick={confirmDelete}>Delete device</Button>
          </>
        }
      >
        <div className="rounded-xl border border-line/70 bg-[#080d15]/55 px-3.5 py-3 text-[12.5px] text-mist">
          <span className="font-semibold text-snow">{draft.virtual_devices.find((v) => v.id === deleteId)?.name}</span>
          <span className="mono ml-2 text-[11px] text-fog">a4l_v_{deleteId}</span>
        </div>
      </Modal>
    </div>
  );
}

function StepCard({ n, title, text }: { n: string; title: string; text: string }) {
  return (
    <div className="rounded-2xl border border-line/70 bg-[#080d15]/55 p-4">
      <div className="flex items-center gap-2.5">
        <span className="mono text-[11px] font-semibold text-azure2">{n}</span>
        <span className="text-[12.5px] font-semibold text-snow">{title}</span>
      </div>
      <p className="mt-2 text-[11.5px] leading-relaxed text-fog">{text}</p>
    </div>
  );
}

function DeviceSection({
  title,
  subtitle,
  icon: Icon,
  accent,
  devices: vdevs,
  draft,
  liveNodes,
  running,
  meters,
  onAdd,
  addLabel,
  addDisabled,
  onEdit,
  onDelete,
  onToggle,
}: {
  title: string;
  subtitle: string;
  icon: LucideIcon;
  accent: "violet" | "cyan";
  devices: VirtualDevice[];
  draft: ReturnType<typeof useApp.getState>["draft"];
  liveNodes: Set<string>;
  running: boolean;
  meters: Map<string, { peak: number; rms: number; peak_hold: number }>;
  onAdd: () => void;
  addLabel: string;
  addDisabled: boolean;
  onEdit: (v: VirtualDevice) => void;
  onDelete: (id: string) => void;
  onToggle: (v: VirtualDevice) => void;
}) {
  const accentBox = accent === "violet" ? "border-[#4c3880]/55 bg-[#1c1433]/60 text-violet" : "border-[#1a5169]/55 bg-[#0a2230]/65 text-cyanish";
  const accentBorder = accent === "violet" ? "hover:border-[#5b45a0]/70" : "hover:border-[#237393]/70";
  return (
    <Panel className="p-5">
      <PanelHeader
        eyebrow={`${vdevs.length} configured`}
        title={title}
        subtitle={subtitle}
        icon={Icon}
        actions={
          <Button variant="secondary" size="sm" icon={Plus} disabled={addDisabled} onClick={onAdd}>
            {addLabel}
          </Button>
        }
      />
      <div className="mt-4 grid grid-cols-1 gap-3 lg:grid-cols-2">
        {vdevs.length === 0 ? (
          <div className="col-span-full rounded-2xl border border-dashed border-line2/70 px-5 py-7 text-center text-[12px] leading-relaxed text-fog">
            No {title.toLowerCase()} defined. Use “{addLabel}” to add one to the draft.
          </div>
        ) : (
          vdevs.map((v) => {
            const node = virtualNodeName(v.id);
            const live = running && v.enabled && liveNodes.has(node);
            const prefix = v.kind === "input" ? `vin:${v.id}:` : `vout:${v.id}:`;
            const routeCount = draft.routing.connections.filter((c) => (v.kind === "input" ? c.source.startsWith(prefix) : c.destination.startsWith(prefix))).length;
            const chMeters = Array.from({ length: v.channels }, (_, i) => meters.get(`${prefix}${i}`));
            return (
              <div
                key={v.id}
                className={cls(
                  "rounded-2xl border bg-[#080d15]/55 p-4 transition-all duration-150",
                  v.enabled ? (accent === "violet" ? "border-line/75" : "border-line/75") : "border-line/50 opacity-65",
                  accentBorder,
                )}
              >
                <div className="flex items-start gap-3">
                  <div className={cls("grid h-10 w-10 shrink-0 place-items-center rounded-xl border", accentBox)}>
                    <Icon size={18} />
                  </div>
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="truncate text-[13.5px] font-semibold text-snow">{v.name}</span>
                      {live ? (
                        <Badge tone="mint" dot>Live node</Badge>
                      ) : v.enabled ? (
                        <Badge tone="slate">Created on apply</Badge>
                      ) : (
                        <Badge tone="amber">Disabled</Badge>
                      )}
                    </div>
                    <div className="mt-1 flex items-center gap-1.5 text-[11px] text-fog">
                      <span>{v.kind === "input" ? "Applications play into it" : "Applications record from it"}</span>
                      <span className="text-fog/40">·</span>
                      <span>{v.channels} channel{v.channels === 1 ? "" : "s"}</span>
                      <span className="text-fog/40">·</span>
                      <span>{routeCount} route{routeCount === 1 ? "" : "s"}</span>
                    </div>
                  </div>
                  <Toggle checked={v.enabled} onChange={() => onToggle(v)} label={`${v.enabled ? "Disable" : "Enable"} ${v.name}`} />
                </div>

                <div className="mt-3 flex items-center gap-2 rounded-lg border border-line/60 bg-[#060a11]/70 px-2.5 py-2">
                  <span className="mono min-w-0 flex-1 truncate text-[11px] text-[#a9c8ff]">{node}</span>
                  <CopyButton text={node} size="sm" label="Node name" className="h-6 px-2 text-[10px]" />
                </div>

                <div className="mt-3 grid gap-1.5" style={{ gridTemplateColumns: `repeat(${Math.min(v.channels, 4)}, minmax(0, 1fr))` }}>
                  {chMeters.map((m, i) => (
                    <div key={i} className="flex items-center gap-1.5">
                      <span className="mono w-4 text-[9px] text-fog/60">{i + 1}</span>
                      <LevelMeter peak={running && v.enabled ? m?.peak ?? 0 : 0} rms={running && v.enabled ? m?.rms ?? 0 : 0} hold={running && v.enabled ? m?.peak_hold ?? 0 : 0} active={running && v.enabled} className="flex-1" />
                    </div>
                  ))}
                </div>

                <div className="mt-3 flex items-center justify-between border-t border-line/50 pt-3">
                  <span className="truncate text-[10.5px] text-fog">
                    {draft.channel_names[`${prefix}0`] ? `Channel 1: ${draft.channel_names[`${prefix}0`]}` : "Default channel names"}
                  </span>
                  <div className="flex items-center gap-1">
                    <IconButton icon={Pencil} label="Edit virtual device" size="sm" onClick={() => onEdit(v)} />
                    <IconButton icon={Trash2} label="Delete virtual device" size="sm" variant="ghost" className="hover:text-rose" onClick={() => onDelete(v.id)} />
                  </div>
                </div>
              </div>
            );
          })
        )}
      </div>
    </Panel>
  );
}
