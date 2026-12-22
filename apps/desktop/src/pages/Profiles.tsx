import {
  AlertTriangle,
  Bookmark,
  BookmarkPlus,
  Check,
  Copy,
  Disc3,
  Download,
  Flame,
  Headphones,
  LayoutGrid,
  Mic2,
  MonitorSpeaker,
  Pencil,
  Plus,
  Podcast,
  RadioTower,
  Save,
  Sparkles,
  Trash2,
  Upload,
  UserRound,
  X,
} from "lucide-react";
import { useMemo, useState } from "react";
import { pickOpenPath, pickSavePath, rpc } from "../lib/bridge";
import { deriveChannels } from "../lib/channels";
import { addDevice, candidatesFor, findDevice } from "../lib/configOps";
import {
  backendLabel,
  cls,
  configsEqual,
  errorCode,
  errorData,
  errorMessage,
  fmtDate,
  fmtRate,
} from "../lib/format";
import { hasPendingChanges, useApp } from "../lib/store";
import type { EngineConfig, Profile, ValidationReport } from "../lib/types";
import {
  Badge,
  Button,
  EmptyState,
  Field,
  IconButton,
  InfoBanner,
  Modal,
  Panel,
  PanelHeader,
  SelectInput,
  TextInput,
  type Tone,
} from "../components/ui";

function profileStyle(p: Profile): { icon: React.ElementType; tone: Tone; box: string } {
  const id = p.id;
  if (id === "builtin:general-desktop") return { icon: MonitorSpeaker, tone: "azure", box: "border-[#274b85]/60 bg-[#10203a]/70 text-azure2" };
  if (id === "builtin:dj-studio") return { icon: Disc3, tone: "violet", box: "border-[#4c3880]/60 bg-[#1c1433]/70 text-violet" };
  if (id === "builtin:dj-master-headphones") return { icon: Headphones, tone: "cyan", box: "border-[#1a5169]/60 bg-[#0a2230]/70 text-cyanish" };
  if (id === "builtin:recording-studio") return { icon: Mic2, tone: "mint", box: "border-[#1a5b49]/60 bg-[#0a2a22]/70 text-mint" };
  if (id === "builtin:podcast-studio") return { icon: Podcast, tone: "amber", box: "border-[#6b4b1b]/60 bg-[#2c200d]/70 text-amber" };
  if (id === "builtin:radio-broadcast") return { icon: RadioTower, tone: "cyan", box: "border-[#1a5169]/60 bg-[#0a2230]/70 text-cyanish" };
  if (id === "builtin:live-performance") return { icon: Flame, tone: "rose", box: "border-[#74283a]/60 bg-[#2e1019]/70 text-rose" };
  return { icon: Bookmark, tone: "slate", box: "border-line2/70 bg-panel3/70 text-mist" };
}

function configSummary(c: EngineConfig) {
  const ins = c.input_devices.length;
  const outs = c.output_devices.length;
  const routes = c.routing.connections.filter((r) => r.enabled).length;
  const vdevs = c.virtual_devices.filter((v) => v.enabled).length;
  return { ins, outs, routes, vdevs };
}

function builtinOrder(p: Profile): number {
  const order = ["general-desktop", "dj-studio", "dj-master-headphones", "recording-studio", "podcast-studio", "radio-broadcast", "live-performance"];
  const i = order.indexOf(p.id.replace("builtin:", ""));
  return i < 0 ? 99 : i;
}

interface ResolveState {
  profile: Profile;
  report: ValidationReport;
  missing: { role: "input" | "output"; oldId: string; key: string }[];
  choices: Record<string, string>;
  baseConfig: EngineConfig;
  stillInvalid?: boolean;
}

function missingFromReport(report: ValidationReport, config: EngineConfig): { role: "input" | "output"; oldId: string; key: string }[] {
  const out: { role: "input" | "output"; oldId: string; key: string }[] = [];
  report.issues.forEach((issue, idx) => {
    if (issue.severity !== "error" || !issue.device_id) return;
    if (!["missing_input_device", "missing_output_device", "wrong_backend_input_device", "wrong_backend_output_device"].includes(issue.code)) return;
    const role: "input" | "output" = issue.field === "output_devices" || issue.code.includes("output") ? "output" : "input";
    out.push({ role, oldId: issue.device_id, key: `${role}:${issue.device_id}:${idx}` });
  });
  // De-duplicate identical role+device pairs.
  const seen = new Set<string>();
  return out.filter((m) => {
    const k = `${m.role}:${m.oldId}`;
    if (seen.has(k)) return false;
    seen.add(k);
    return true;
  });
}

export function Profiles() {
  const store = useApp();
  const { profiles, devices, config, draft, telemetry, addToast, reloadProfiles, setDraft, setPage, reloadOverview } = store;
  const dirty = hasPendingChanges(store);

  const [saveOpen, setSaveOpen] = useState(false);
  const [saveName, setSaveName] = useState("");
  const [saveDesc, setSaveDesc] = useState("");
  const [renameTarget, setRenameTarget] = useState<Profile | null>(null);
  const [renameName, setRenameName] = useState("");
  const [deleteTarget, setDeleteTarget] = useState<Profile | null>(null);
  const [resolving, setResolving] = useState<ResolveState | null>(null);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [importing, setImporting] = useState(false);

  const builtins = useMemo(() => profiles.filter((p) => p.builtin).sort((a, b) => builtinOrder(a) - builtinOrder(b)), [profiles]);
  const custom = useMemo(() => profiles.filter((p) => !p.builtin), [profiles]);
  const activeProfile = useMemo(() => profiles.find((p) => configsEqual(p.config, config)), [profiles, config]);

  const openSave = () => {
    setSaveName(activeProfile ? `${activeProfile.name} (edited)` : "My Configuration");
    setSaveDesc(activeProfile?.description ?? "");
    setSaveOpen(true);
  };

  const saveCurrent = async () => {
    if (!saveName.trim()) {
      addToast("error", "Enter a profile name.");
      return;
    }
    setBusyAction("save");
    try {
      const saved = await rpc<Profile>("profiles.save", { name: saveName.trim(), description: saveDesc.trim(), config: draft });
      await reloadProfiles();
      addToast("success", `Profile “${saved.name}” created from the current configuration.`);
      setSaveOpen(false);
    } catch (e) {
      addToast("error", errorMessage(e));
    } finally {
      setBusyAction(null);
    }
  };

  const doDuplicate = async (p: Profile) => {
    setBusyAction(`dup:${p.id}`);
    try {
      const copy = await rpc<Profile>("profiles.duplicate", { id: p.id });
      await reloadProfiles();
      addToast("success", `Duplicated as “${copy.name}”. It is now editable as a custom profile.`);
    } catch (e) {
      addToast("error", errorMessage(e));
    } finally {
      setBusyAction(null);
    }
  };

  const doRename = async () => {
    if (!renameTarget) return;
    if (!renameName.trim()) {
      addToast("error", "Enter a new name.");
      return;
    }
    setBusyAction("rename");
    try {
      await rpc("profiles.rename", { id: renameTarget.id, name: renameName.trim() });
      await reloadProfiles();
      addToast("success", "Profile renamed.");
      setRenameTarget(null);
    } catch (e) {
      addToast("error", errorMessage(e));
    } finally {
      setBusyAction(null);
    }
  };

  const doDelete = async () => {
    if (!deleteTarget) return;
    setBusyAction("delete");
    try {
      await rpc("profiles.delete", { id: deleteTarget.id });
      await reloadProfiles();
      addToast("success", `Profile “${deleteTarget.name}” deleted.`);
      setDeleteTarget(null);
    } catch (e) {
      addToast("error", errorMessage(e));
    } finally {
      setBusyAction(null);
    }
  };

  const doExport = async (p: Profile) => {
    setBusyAction(`export:${p.id}`);
    try {
      const safe = p.name.replace(/[^a-zA-Z0-9._-]+/g, "-").replace(/^-+|-+$/g, "") || "profile";
      const path = await pickSavePath(`${safe}.a4l-profile.toml`, [{ name: "ASIO4LINUX Profile", extensions: ["toml"] }]);
      if (!path) return;
      const res = await rpc<{ path: string; filename: string }>("profiles.export", { id: p.id, path });
      addToast("success", `Profile exported to ${res.path}`);
    } catch (e) {
      addToast("error", errorMessage(e));
    } finally {
      setBusyAction(null);
    }
  };

  const doImport = async () => {
    setImporting(true);
    try {
      const path = await pickOpenPath([{ name: "ASIO4LINUX Profile", extensions: ["toml", "profile"] }]);
      if (!path) return;
      const imported = await rpc<Profile>("profiles.import", { path });
      await reloadProfiles();
      addToast("success", `Imported “${imported.name}” as a new custom profile.`);
    } catch (e) {
      addToast("error", errorMessage(e));
    } finally {
      setImporting(false);
    }
  };

  const applyProfile = async (p: Profile, override?: EngineConfig) => {
    setBusyAction(`apply:${p.id}`);
    try {
      const res = await rpc<{ profile: Profile; telemetry: typeof telemetry; config: EngineConfig }>("profiles.apply", {
        id: p.id,
        start: true,
        override_config: override ?? null,
      });
      store.setAppliedConfig(res.config, res.telemetry);
      await reloadProfiles();
      addToast("success", `Profile “${p.name}” applied and the audio engine is running.`);
      setResolving(null);
    } catch (e) {
      if (errorCode(e) === "validation_failed") {
        const report = errorData(e)?.report as ValidationReport | undefined;
        if (report) {
          const base = override ?? p.config;
          const missing = missingFromReport(report, base);
          const choices: Record<string, string> = {};
          const used = new Set<string>([...base.input_devices, ...base.output_devices].filter((id) => devices.devices.some((d) => d.id === id)));
          for (const m of missing) {
            const candidates = candidatesFor(devices, base.backend, m.role).filter((c) => !used.has(c.id));
            if (candidates[0]) {
              choices[m.key] = candidates[0].id;
              used.add(candidates[0].id);
            } else {
              choices[m.key] = "";
            }
          }
          setResolving({ profile: p, report, missing, choices, baseConfig: base });
          return;
        }
      }
      addToast("error", errorMessage(e));
    } finally {
      setBusyAction(null);
    }
  };

  const resolveAndApply = () => {
    if (!resolving) return;
    const { profile, missing, choices, baseConfig } = resolving;
    const next: EngineConfig = JSON.parse(JSON.stringify(baseConfig));
    const replacement: Record<string, string> = {};
    for (const m of missing) {
      const chosen = choices[m.key];
      if (chosen) replacement[`${m.role}:${m.oldId}`] = chosen;
    }
    const used = new Set<string>();
    const mapList = (ids: string[], role: "input" | "output"): string[] => {
      const out: string[] = [];
      for (const id of ids) {
        const dev = findDevice(devices, id);
        const usable = dev && dev.backend === baseConfig.backend && (role === "input" ? dev.input_channels > 0 : dev.output_channels > 0);
        const newId = usable ? id : replacement[`${role}:${id}`];
        if (newId && !used.has(newId)) {
          out.push(newId);
          used.add(newId);
        }
      }
      return out;
    };
    next.input_devices = mapList(baseConfig.input_devices, "input");
    next.output_devices = mapList(baseConfig.output_devices, "output");
    // Keep only routes whose channels still exist after substitution.
    const layout = deriveChannels(next, devices.devices);
    const src = new Set(layout.sources.map((c) => c.id));
    const dst = new Set(layout.destinations.map((c) => c.id));
    next.routing.connections = next.routing.connections.filter((r) => src.has(r.source) && dst.has(r.destination));
    // Drop custom channel names that belonged to removed devices.
    for (const k of Object.keys(next.channel_names)) {
      if (k.startsWith("in:") || k.startsWith("out:")) {
        const valid = k.startsWith("in:") ? src.has(k) : dst.has(k);
        if (!valid) delete next.channel_names[k];
      }
    }
    void applyProfile(profile, next);
  };

  return (
    <div className="mx-auto max-w-[1500px] space-y-6 fade-in">
      <Panel className="relative overflow-hidden p-5">
        <div className="pointer-events-none absolute -right-16 -top-24 h-64 w-64 rounded-full bg-azure/10 blur-3xl" />
        <div className="relative flex flex-wrap items-center justify-between gap-4">
          <div className="flex items-start gap-3.5">
            <div className="grid h-11 w-11 shrink-0 place-items-center rounded-2xl border border-[#274b85]/60 bg-[#10203a]/70 text-azure2">
              <LayoutGrid size={20} />
            </div>
            <div>
              <div className="eyebrow mb-1">Configuration library</div>
              <h2 className="text-[19px] font-semibold tracking-[-0.02em] text-snow">Profiles</h2>
              <p className="mt-1 max-w-[690px] text-[12.5px] leading-relaxed text-fog">
                A profile stores backend, devices, sample rate, buffer, channel mappings, the full routing matrix, virtual devices and synchronisation settings. Apply one to switch your entire studio setup in a single step.
              </p>
            </div>
          </div>
          <div className="flex flex-wrap items-center gap-2.5">
            {dirty ? <Badge tone="amber">Draft has unsaved changes</Badge> : null}
            <Button variant="secondary" icon={Upload} loading={importing} onClick={() => void doImport()}>
              Import Profile
            </Button>
            <Button variant="primary" icon={BookmarkPlus} onClick={openSave}>
              Save Current Configuration
            </Button>
          </div>
        </div>
        <div className="relative mt-4 flex flex-wrap items-center gap-x-5 gap-y-1.5 text-[11.5px] text-fog">
          <span><span className="mono text-mist">{builtins.length}</span> built-in templates</span>
          <span><span className="mono text-mist">{custom.length}</span> custom profile{custom.length === 1 ? "" : "s"}</span>
          {activeProfile ? (
            <span className="inline-flex items-center gap-1.5 text-mint"><Check size={12} /> Applied configuration matches “{activeProfile.name}”</span>
          ) : (
            <span className="inline-flex items-center gap-1.5 text-fog"><Sparkles size={12} /> Current configuration is not stored as a profile</span>
          )}
          {dirty ? <span className="text-amber">“Save Current Configuration” stores the draft, not the running configuration.</span> : null}
        </div>
      </Panel>

      {/* Built-in templates */}
      <section>
        <PanelHeader
          eyebrow="Starting points"
          title="Built-in Templates"
          subtitle="Generated for your currently connected hardware. Built-ins cannot be edited or deleted — duplicate one to customise it."
          icon={Sparkles}
          className="mb-3 px-1"
        />
        <div className="grid grid-cols-1 gap-4 md:grid-cols-2 xl:grid-cols-3">
          {builtins.map((p) => (
            <ProfileCard
              key={p.id}
              profile={p}
              active={activeProfile?.id === p.id}
              devices={devices}
              busy={busyAction === `apply:${p.id}`}
              anyBusy={busyAction !== null}
              onApply={() => void applyProfile(p)}
              onDuplicate={() => void doDuplicate(p)}
              onExport={() => void doExport(p)}
            />
          ))}
        </div>
      </section>

      {/* Custom */}
      <section>
        <PanelHeader
          eyebrow="Your library"
          title="Custom Profiles"
          subtitle="Stored as individual TOML files in your configuration directory. Export them to share, or import profiles from other machines."
          icon={UserRound}
          className="mb-3 px-1"
          actions={
            <Button variant="secondary" size="sm" icon={Plus} onClick={openSave}>
              New from current
            </Button>
          }
        />
        {custom.length === 0 ? (
          <Panel className="p-6">
            <EmptyState
              icon={Bookmark}
              title="No custom profiles yet"
              description="Tune your devices, buffer size and routing, then choose “Save Current Configuration”. Built-in templates can also be duplicated as a starting point."
              action={
                <Button variant="primary" icon={BookmarkPlus} onClick={openSave}>
                  Save Current Configuration
                </Button>
              }
            />
          </Panel>
        ) : (
          <div className="grid grid-cols-1 gap-4 md:grid-cols-2 xl:grid-cols-3">
            {custom.map((p) => (
              <ProfileCard
                key={p.id}
                profile={p}
                active={activeProfile?.id === p.id}
                devices={devices}
                busy={busyAction === `apply:${p.id}`}
                anyBusy={busyAction !== null}
                onApply={() => void applyProfile(p)}
                onDuplicate={() => void doDuplicate(p)}
                onExport={() => void doExport(p)}
                onRename={() => {
                  setRenameTarget(p);
                  setRenameName(p.name);
                }}
                onDelete={() => setDeleteTarget(p)}
              />
            ))}
          </div>
        )}
      </section>

      {/* Save modal */}
      <Modal
        open={saveOpen}
        onClose={() => setSaveOpen(false)}
        title="Save current configuration as profile"
        subtitle="Stores the draft configuration shown in the editor, including any routing changes you have not applied yet."
        icon={BookmarkPlus}
        footer={
          <>
            <Button variant="ghost" onClick={() => setSaveOpen(false)}>Cancel</Button>
            <Button variant="primary" icon={Save} loading={busyAction === "save"} disabled={!saveName.trim()} onClick={() => void saveCurrent()}>
              Save Profile
            </Button>
          </>
        }
      >
        <div className="space-y-4">
          <Field label="Profile name">
            <TextInput value={saveName} onChange={(e) => setSaveName(e.target.value)} placeholder="e.g. Studio A — Tracking" autoFocus />
          </Field>
          <Field label="Description" hint="Optional. Note the hardware this profile expects and what it is used for.">
            <textarea
              value={saveDesc}
              onChange={(e) => setSaveDesc(e.target.value)}
              rows={3}
              className="w-full resize-none rounded-[10px] border border-line2/80 bg-[#080d15] px-3 py-2 text-[13px] text-snow outline-none transition placeholder:text-fog/50 focus:border-azure/70 focus:ring-2 focus:ring-azure/15"
            />
          </Field>
          <SummaryBox config={draft} devices={devices} />
        </div>
      </Modal>

      {/* Rename */}
      <Modal
        open={renameTarget !== null}
        onClose={() => setRenameTarget(null)}
        title="Rename profile"
        icon={Pencil}
        size="sm"
        footer={
          <>
            <Button variant="ghost" onClick={() => setRenameTarget(null)}>Cancel</Button>
            <Button variant="primary" icon={Check} loading={busyAction === "rename"} disabled={!renameName.trim()} onClick={() => void doRename()}>
              Rename
            </Button>
          </>
        }
      >
        <Field label="New name">
          <TextInput value={renameName} onChange={(e) => setRenameName(e.target.value)} autoFocus onKeyDown={(e) => e.key === "Enter" && void doRename()} />
        </Field>
      </Modal>

      {/* Delete */}
      <Modal
        open={deleteTarget !== null}
        onClose={() => setDeleteTarget(null)}
        title="Delete custom profile?"
        subtitle="This removes the profile file from disk. The running audio engine and current configuration are not affected."
        icon={Trash2}
        size="sm"
        footer={
          <>
            <Button variant="ghost" onClick={() => setDeleteTarget(null)}>Cancel</Button>
            <Button variant="danger" icon={Trash2} loading={busyAction === "delete"} onClick={() => void doDelete()}>
              Delete Profile
            </Button>
          </>
        }
      >
        <div className="rounded-xl border border-line/70 bg-[#080d15]/55 px-3.5 py-3 text-[12.5px] text-mist">
          <span className="font-semibold text-snow">{deleteTarget?.name}</span>
          {deleteTarget ? <span className="mono ml-2 text-[11px] text-fog">{deleteTarget.id}.toml</span> : null}
        </div>
      </Modal>

      {/* Resolve missing devices / invalid profile */}
      {resolving ? (
        <ResolveModal
          state={resolving}
          devices={devices}
          busy={busyAction === `apply:${resolving.profile.id}`}
          onClose={() => setResolving(null)}
          onChoice={(key, value) => setResolving((r) => (r ? { ...r, choices: { ...r.choices, [key]: value } } : r))}
          onResolve={resolveAndApply}
          onEdit={() => {
            setDraft(() => resolving.baseConfig);
            setResolving(null);
            setPage("devices");
          }}
        />
      ) : null}
    </div>
  );
}

function ProfileCard({
  profile: p,
  active,
  devices,
  busy,
  anyBusy,
  onApply,
  onDuplicate,
  onExport,
  onRename,
  onDelete,
}: {
  profile: Profile;
  active: boolean;
  devices: ReturnType<typeof useApp.getState>["devices"];
  busy: boolean;
  anyBusy: boolean;
  onApply: () => void;
  onDuplicate: () => void;
  onExport: () => void;
  onRename?: () => void;
  onDelete?: () => void;
}) {
  const style = profileStyle(p);
  const Icon = style.icon;
  const s = configSummary(p.config);
  return (
    <article
      className={cls(
        "group relative flex flex-col overflow-hidden rounded-2xl border bg-gradient-to-b from-[#111a2a]/90 to-[#0b111b]/95 p-4 shadow-[0_18px_40px_-28px_rgba(0,0,0,0.9)] transition-all duration-150 hover:border-line2",
        active ? "border-[#4b78c7]/70 shadow-[0_0_44px_-20px_rgba(79,141,255,0.65)]" : "border-line/70",
      )}
    >
      {active ? <div className="absolute inset-x-0 top-0 h-[2px] bg-gradient-to-r from-transparent via-azure to-transparent" /> : null}
      <div className="flex items-start gap-3">
        <div className={cls("grid h-10 w-10 shrink-0 place-items-center rounded-xl border", style.box)}>
          <Icon size={18} strokeWidth={1.9} />
        </div>
        <div className="min-w-0 flex-1">
          <div className="flex flex-wrap items-center gap-1.5">
            <h3 className="truncate text-[13.5px] font-semibold text-snow">{p.name}</h3>
            {p.builtin ? <Badge tone="slate">Built-in</Badge> : <Badge tone="azure">Custom</Badge>}
            {active ? <Badge tone="mint" dot>Active</Badge> : null}
          </div>
          <div className="mt-0.5 text-[10.5px] text-fog">
            {p.builtin ? "Template generated from connected hardware" : `Updated ${fmtDate(p.updated_at)}`}
          </div>
        </div>
      </div>

      <p className="mt-3 line-clamp-3 min-h-[54px] text-[12px] leading-relaxed text-fog">{p.description || "No description."}</p>

      <div className="mt-3 grid grid-cols-2 gap-1.5 text-[11px]">
        <div className="flex items-center gap-1.5 rounded-lg border border-line/60 bg-[#080d15]/50 px-2.5 py-1.5">
          <span className="text-fog">Backend</span>
          <span className="ml-auto font-medium text-mist">{backendLabel(p.config.backend)}</span>
        </div>
        <div className="flex items-center gap-1.5 rounded-lg border border-line/60 bg-[#080d15]/50 px-2.5 py-1.5">
          <span className="text-fog">Clock</span>
          <span className="mono ml-auto text-mist">{fmtRate(p.config.sample_rate)} / {p.config.buffer_frames}</span>
        </div>
        <div className="flex items-center gap-1.5 rounded-lg border border-line/60 bg-[#080d15]/50 px-2.5 py-1.5">
          <span className="text-fog">Devices</span>
          <span className="mono ml-auto text-mist">{s.ins} in · {s.outs} out</span>
        </div>
        <div className="flex items-center gap-1.5 rounded-lg border border-line/60 bg-[#080d15]/50 px-2.5 py-1.5">
          <span className="text-fog">Routes</span>
          <span className="mono ml-auto text-mist">{s.routes} on · {s.vdevs} virt</span>
        </div>
      </div>

      <div className="mt-3 flex items-center gap-2 border-t border-line/60 pt-3">
        <Button variant={active ? "secondary" : "primary"} size="sm" icon={busy ? undefined : Check} loading={busy} disabled={anyBusy} onClick={onApply} className="flex-1 justify-center">
          {active ? "Reload & Restart" : "Apply & Start"}
        </Button>
        <IconButton icon={Copy} label="Duplicate profile" size="md" variant="secondary" disabled={anyBusy} onClick={onDuplicate} />
        <IconButton icon={Download} label="Export profile" size="md" variant="secondary" disabled={anyBusy} onClick={onExport} />
        {onRename ? <IconButton icon={Pencil} label="Rename profile" size="md" variant="ghost" disabled={anyBusy} onClick={onRename} /> : null}
        {onDelete ? <IconButton icon={Trash2} label="Delete profile" size="md" variant="ghost" disabled={anyBusy} onClick={onDelete} className="hover:text-rose" /> : null}
      </div>
      {devices.devices.length === 0 ? (
        <div className="mt-2 flex items-center gap-1.5 text-[10.5px] text-amber"><AlertTriangle size={11} /> No hardware discovered</div>
      ) : null}
    </article>
  );
}

function SummaryBox({ config: c, devices }: { config: EngineConfig; devices: ReturnType<typeof useApp.getState>["devices"] }) {
  const s = configSummary(c);
  const resolvedChannels = deriveChannels(c, devices.devices);
  return (
    <div className="rounded-xl border border-line/70 bg-[#080d15]/55 p-3.5 text-[11.5px] leading-relaxed text-fog">
      <div className="flex flex-wrap gap-x-4 gap-y-1 text-mist">
        <span>{backendLabel(c.backend)}</span>
        <span>{fmtRate(c.sample_rate)} · {c.buffer_frames} frames × {c.periods}</span>
        <span>{s.ins} input · {s.outs} output device{s.ins + s.outs === 1 ? "" : "s"}</span>
        <span>{s.routes} active route{s.routes === 1 ? "" : "s"}</span>
        <span>{s.vdevs} enabled virtual device{s.vdevs === 1 ? "" : "s"}</span>
      </div>
      <div className="mt-1.5">
        {resolvedChannels.sources.length} source / {resolvedChannels.destinations.length} destination channels available with the currently connected hardware.
      </div>
    </div>
  );
}

function ResolveModal({
  state,
  devices,
  busy,
  onClose,
  onChoice,
  onResolve,
  onEdit,
}: {
  state: ResolveState;
  devices: ReturnType<typeof useApp.getState>["devices"];
  busy: boolean;
  onClose: () => void;
  onChoice: (key: string, value: string) => void;
  onResolve: () => void;
  onEdit: () => void;
}) {
  const { profile, missing, choices, baseConfig, report } = state;
  const otherErrors = report.issues.filter((i) => i.severity === "error" && !i.code.startsWith("missing_") && !i.code.startsWith("wrong_backend"));
  const missingList = missing;
  const allChosen = missingList.every((m) => !!choices[m.key]);
  const backendAvailable = devices.backends.find((b) => b.backend === baseConfig.backend)?.available ?? false;

  return (
    <Modal
      open
      onClose={onClose}
      title={missingList.length > 0 ? "Resolve devices for this profile" : "Profile cannot be applied as-is"}
      subtitle={`“${profile.name}” references hardware or settings that are not currently valid on this machine. Resolve the items below, or load the profile into the editor and adjust it manually.`}
      icon={AlertTriangle}
      size="lg"
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>Cancel</Button>
          <Button variant="secondary" icon={Pencil} onClick={onEdit}>Edit in Engine Settings</Button>
          {missingList.length > 0 ? (
            <Button variant="primary" icon={Check} disabled={!allChosen || busy} loading={busy} onClick={onResolve}>
              Resolve &amp; Apply
            </Button>
          ) : null}
        </>
      }
    >
      <div className="space-y-4">
        {!backendAvailable ? (
          <InfoBanner tone="rose" icon={AlertTriangle} title={`${backendLabel(baseConfig.backend)} backend unavailable`}>
            This profile needs the {backendLabel(baseConfig.backend)} backend, which is not available right now. Reconnect or start the backend, or edit the profile with another backend.
          </InfoBanner>
        ) : null}

        {missingList.length > 0 ? (
          <div className="space-y-2.5">
            <div className="eyebrow text-[10px] text-mist">Missing or incompatible devices</div>
            {missingList.map((m) => {
              const candidates = candidatesFor(devices, baseConfig.backend, m.role);
              const chosen = choices[m.key] ?? "";
              const usedElsewhere = new Set(
                missingList.filter((x) => x.key !== m.key && choices[x.key]).map((x) => choices[x.key]),
              );
              return (
                <div key={m.key} className="rounded-2xl border border-line/70 bg-[#080d15]/55 p-3.5">
                  <div className="flex flex-wrap items-center gap-2">
                    <Badge tone={m.role === "input" ? "mint" : "azure"}>{m.role === "input" ? "Input device" : "Output device"}</Badge>
                    <span className="mono text-[11.5px] text-mist">{m.oldId}</span>
                    <span className="ml-auto text-[11px] text-fog">was not found in {backendLabel(baseConfig.backend)}</span>
                  </div>
                  <div className="mt-2.5 flex items-center gap-2">
                    <span className="shrink-0 text-[12px] text-fog">Replace with</span>
                    <SelectInput value={chosen} onChange={(e) => onChoice(m.key, e.target.value)} className="h-9 flex-1">
                      <option value="">— Do not substitute (remove) —</option>
                      {candidates.map((c) => (
                        <option key={c.id} value={c.id} disabled={usedElsewhere.has(c.id)}>
                          {c.name} · {m.role === "input" ? c.input_channels : c.output_channels} ch · {c.status === "busy" ? "in use" : "available"}
                        </option>
                      ))}
                    </SelectInput>
                  </div>
                  {candidates.length === 0 ? (
                    <div className="mt-2 text-[11.5px] text-amber">No compatible {m.role} device is currently connected for {backendLabel(baseConfig.backend)}. Reconnect the original hardware or use “Edit in Engine Settings”.</div>
                  ) : null}
                </div>
              );
            })}
            <p className="text-[11.5px] leading-relaxed text-fog">
              “Resolve &amp; Apply” substitutes the selected devices and removes routes, channel names and mappings that referenced the missing channels. Required: {[...new Set(baseConfig.input_devices.map((id, i) => `${id}`))].length} device reference(s) checked.
            </p>
          </div>
        ) : null}

        {otherErrors.length > 0 ? (
          <div className="space-y-2">
            <div className="eyebrow text-[10px] text-mist">Other blocking issues</div>
            {otherErrors.map((e, i) => (
              <div key={i} className="flex items-start gap-2.5 rounded-xl border border-[#74283a]/55 bg-[#2e1019]/55 px-3.5 py-2.5 text-[12px] leading-relaxed text-[#ffc0cd]">
                <AlertTriangle size={14} className="mt-0.5 shrink-0 text-rose" />
                <div>
                  <div className="font-medium text-snow">{e.code.replace(/_/g, " ")}</div>
                  <div className="mt-0.5 text-mist">{e.message}</div>
                </div>
              </div>
            ))}
            {!missingList.length ? <p className="text-[11.5px] text-fog">Edit the profile in the editor to resolve these settings (for example choose a supported sample rate or buffer size).</p> : null}
          </div>
        ) : null}

        {missingList.length === 0 && otherErrors.length === 0 ? (
          <InfoBanner tone="amber" icon={AlertTriangle}>The profile could not be validated for an unexpected reason. Try applying it again or load it into the editor.</InfoBanner>
        ) : null}
      </div>
    </Modal>
  );
}
