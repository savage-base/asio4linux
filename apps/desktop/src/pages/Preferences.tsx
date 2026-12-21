import {
  BellRing,
  CheckCircle2,
  Copy,
  FolderOpen,
  Gauge,
  HeartPulse,
  Info,
  Monitor,
  Play,
  RefreshCw,
  RotateCcw,
  Save,
  Server,
  Settings,
  Shield,
  SlidersHorizontal,
  Timer,
  Waves,
} from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { rpc } from "../lib/bridge";
import {
  Badge,
  Button,
  CopyButton,
  Field,
  InfoBanner,
  Panel,
  PanelHeader,
  Segmented,
  Slider,
  Toggle,
} from "../components/ui";
import { cls, errorMessage, fmtDate } from "../lib/format";
import { useApp } from "../lib/store";
import type { Preferences as DaemonPreferences } from "../lib/types";
import { useUiPrefs } from "../lib/uiPrefs";

export function Preferences() {
  const { preferences, addToast, overview, reloadOverview, setPage } = useApp();
  const [form, setForm] = useState<DaemonPreferences>(preferences);
  const [saving, setSaving] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const [uiPrefs, setUiPrefsLocal, resetUi] = useUiPrefs();
  const [uiDirty, setUiDirty] = useState(false);

  useEffect(() => {
    setForm(preferences);
  }, [preferences]);

  const dirty = useMemo(() => JSON.stringify(form) !== JSON.stringify(preferences), [form, preferences]);

  const patch = (p: Partial<DaemonPreferences>) => setForm((f) => ({ ...f, ...p }));

  const save = async () => {
    setSaving(true);
    try {
      const saved = await rpc<DaemonPreferences>("preferences.set", { ...form });
      useApp.setState({ preferences: saved });
      addToast("success", "Daemon preferences saved.");
    } catch (e) {
      addToast("error", errorMessage(e));
    } finally {
      setSaving(false);
    }
  };

  const refreshOverview = async () => {
    setRefreshing(true);
    try {
      await reloadOverview();
    } finally {
      setRefreshing(false);
    }
  };

  const updateUi = (patch: Partial<typeof uiPrefs>) => {
    setUiPrefsLocal({ ...uiPrefs, ...patch });
    setUiDirty(true);
  };

  const locations = overview
    ? [
        { label: "Configuration directory", value: overview.config_dir, hint: "config.toml and preferences.toml" },
        { label: "Profiles directory", value: overview.profiles_dir, hint: "One TOML file per custom profile" },
        { label: "Default exports directory", value: overview.exports_dir, hint: "Diagnostic reports and quick profile exports" },
        { label: "Control socket", value: overview.socket_path, hint: "Private Unix socket (0600) used by the desktop app and CLI" },
      ]
    : [];

  return (
    <div className="mx-auto max-w-[1400px] space-y-5 fade-in">
      <div className="grid grid-cols-12 gap-5">
        {/* Daemon preferences */}
        <div className="col-span-12 space-y-5 xl:col-span-7">
          <Panel className="p-5">
            <PanelHeader
              eyebrow="Engine daemon"
              title="Daemon Behaviour"
              subtitle="Stored in preferences.toml and applied by the ASIO4LINUX engine service. These settings are global and not part of audio profiles."
              icon={SlidersHorizontal}
              actions={dirty ? <Badge tone="amber">Unsaved changes</Badge> : <Badge tone="mint">Saved</Badge>}
            />
            <div className="mt-5 space-y-3">
              <PrefToggle
                icon={Play}
                title="Start audio engine when the daemon starts"
                description="Useful with the systemd user service or when the desktop app launches the daemon. Off by default so the engine only opens hardware when you ask it to."
                checked={form.auto_start_engine}
                onChange={(v) => patch({ auto_start_engine: v })}
              />
              <PrefToggle
                icon={HeartPulse}
                title="Automatically recover from failures & device disconnects"
                description="If a worker fails or an active device disappears, the engine stops cleanly and retries the current configuration up to 8 times, two seconds apart. Recovery attempts are shown in telemetry and the event history."
                checked={form.auto_recover}
                onChange={(v) => patch({ auto_recover: v })}
              />
              <PrefToggle
                icon={BellRing}
                title="Confirm before interrupting a running engine"
                description="Controls whether the interface asks for confirmation before applying changes that restart a running engine. The draft bar always states clearly when a restart will happen."
                checked={form.confirm_restart}
                onChange={(v) => patch({ confirm_restart: v })}
              />

              <div className="rounded-xl border border-line/70 bg-[#080d15]/55 px-4 py-3.5">
                <div className="flex items-center justify-between">
                  <div className="flex items-center gap-2.5">
                    <span className="grid h-8 w-8 place-items-center rounded-lg border border-[#274b85]/55 bg-[#10203a]/65 text-azure2"><Timer size={15} /></span>
                    <div>
                      <div className="text-[12.5px] font-semibold text-snow">Telemetry push interval</div>
                      <div className="mt-0.5 text-[11px] text-fog">How often live telemetry events are sent to connected clients (UI, D-Bus, scripts).</div>
                    </div>
                  </div>
                  <span className="mono shrink-0 pl-3 text-[13px] font-semibold text-azure2">{form.telemetry_interval_ms} ms · {Math.round(1000 / form.telemetry_interval_ms)} Hz</span>
                </div>
                <Slider value={form.telemetry_interval_ms} min={20} max={500} step={10} onChange={(v) => patch({ telemetry_interval_ms: v })} className="mt-3" />
                <div className="mt-1.5 flex justify-between text-[10.5px] text-fog"><span>20 ms · smoothest meters</span><span>100 ms · low overhead</span><span>500 ms</span></div>
              </div>

              <div className="rounded-xl border border-line/70 bg-[#080d15]/55 px-4 py-3.5">
                <div className="flex items-center justify-between">
                  <div className="flex items-center gap-2.5">
                    <span className="grid h-8 w-8 place-items-center rounded-lg border border-[#4c3880]/55 bg-[#1c1433]/65 text-violet"><Gauge size={15} /></span>
                    <div>
                      <div className="text-[12.5px] font-semibold text-snow">XRUN history length</div>
                      <div className="mt-0.5 text-[11px] text-fog">Maximum number of XRUN, dropout and recovery events kept in memory by the daemon.</div>
                    </div>
                  </div>
                  <span className="mono shrink-0 pl-3 text-[13px] font-semibold text-azure2">{form.xrun_history_limit}</span>
                </div>
                <Slider value={form.xrun_history_limit} min={20} max={1000} step={20} onChange={(v) => patch({ xrun_history_limit: v })} className="mt-3" />
                <div className="mt-1.5 flex justify-between text-[10.5px] text-fog"><span>20</span><span>300 · default</span><span>1000 events</span></div>
              </div>
            </div>

            <div className="mt-5 flex items-center justify-between gap-3 border-t border-line/60 pt-4">
              <span className="text-[11.5px] text-fog">
                {dirty ? "You have unsaved daemon preference changes." : "Daemon preferences are in sync with the running daemon."}
              </span>
              <div className="flex items-center gap-2">
                <Button variant="ghost" icon={RotateCcw} disabled={!dirty || saving} onClick={() => setForm(preferences)}>
                  Reset
                </Button>
                <Button variant="primary" icon={Save} loading={saving} disabled={!dirty || saving} onClick={() => void save()}>
                  Save Preferences
                </Button>
              </div>
            </div>
          </Panel>

          {/* Interface preferences */}
          <Panel className="p-5">
            <PanelHeader
              eyebrow="This desktop app"
              title="Interface Preferences"
              subtitle="Stored locally for this desktop application only (webview local storage). They do not change engine behaviour."
              icon={Monitor}
              actions={uiDirty ? <Badge tone="amber">Updated locally</Badge> : null}
            />
            <div className="mt-5 space-y-4">
              <div className="rounded-xl border border-line/70 bg-[#080d15]/55 px-4 py-3.5">
                <div className="flex flex-wrap items-center justify-between gap-3">
                  <div className="flex items-center gap-2.5">
                    <span className="grid h-8 w-8 place-items-center rounded-lg border border-[#1a5b49]/55 bg-[#0a2a22]/65 text-mint"><Waves size={15} /></span>
                    <div>
                      <div className="text-[12.5px] font-semibold text-snow">Meter peak-hold duration</div>
                      <div className="mt-0.5 text-[11px] text-fog">How long the white peak marker stays visible on channel meters in the Performance Monitor.</div>
                    </div>
                  </div>
                  <Segmented
                    size="sm"
                    value={uiPrefs.meterHoldMs}
                    onChange={(v) => updateUi({ meterHoldMs: v })}
                    options={[
                      { value: 500, label: "0.5 s" },
                      { value: 1500, label: "1.5 s" },
                      { value: 3000, label: "3 s" },
                      { value: 6000, label: "6 s" },
                    ]}
                  />
                </div>
              </div>
              <div className="flex items-center justify-between gap-4 rounded-xl border border-line/70 bg-[#080d15]/55 px-4 py-3.5">
                <div className="flex items-center gap-2.5">
                  <span className="grid h-8 w-8 place-items-center rounded-lg border border-line2/60 bg-panel3/60 text-mist"><Gauge size={15} /></span>
                  <div>
                    <div className="text-[12.5px] font-semibold text-snow">Show numeric dB readout on meters</div>
                    <div className="mt-0.5 text-[11px] text-fog">Displays peak / RMS values in dBFS under each channel strip. Turn off for a cleaner look.</div>
                  </div>
                </div>
                <Toggle checked={uiPrefs.showMeterDb} onChange={(v) => updateUi({ showMeterDb: v })} label="Show dB readout" />
              </div>
              <div className="flex items-center justify-between gap-3">
                <span className="text-[11.5px] text-fog">Interface preferences apply immediately.</span>
                <div className="flex items-center gap-2">
                  <Button
                    variant="ghost"
                    icon={RotateCcw}
                    onClick={() => {
                      resetUi();
                      setUiDirty(false);
                    }}
                  >
                    Reset Interface Preferences
                  </Button>
                  <Button variant="secondary" icon={CheckCircle2} onClick={() => setUiDirty(false)}>
                    Done
                  </Button>
                </div>
              </div>
            </div>
          </Panel>
        </div>

        {/* Right column */}
        <div className="col-span-12 space-y-5 xl:col-span-5">
          <Panel className="p-5">
            <PanelHeader
              eyebrow="Filesystem"
              title="Locations"
              subtitle="All paths are per-user. The daemon never needs root and never writes outside your home directory or XDG runtime directory."
              icon={FolderOpen}
              actions={
                <Button variant="ghost" size="sm" icon={RefreshCw} loading={refreshing} onClick={() => void refreshOverview()}>
                  Refresh
                </Button>
              }
            />
            <div className="mt-4 space-y-2">
              {locations.length === 0 ? (
                <div className="text-[12px] text-fog">Overview not loaded yet.</div>
              ) : (
                locations.map((l) => (
                  <div key={l.label} className="rounded-xl border border-line/70 bg-[#080d15]/55 px-3.5 py-3">
                    <div className="flex items-center justify-between gap-2">
                      <span className="text-[11.5px] font-medium text-mist">{l.label}</span>
                      <CopyButton text={l.value} label="Copy" size="sm" className="h-6 px-2 text-[10px]" />
                    </div>
                    <div className="mono mt-1.5 break-all text-[11px] leading-relaxed text-[#a9c8ff]">{l.value}</div>
                    <div className="mt-1 text-[10.5px] text-fog">{l.hint}</div>
                  </div>
                ))
              )}
            </div>
            <div className="mt-3 flex items-center gap-2 text-[10.5px] text-fog">
              <Info size={12} /> Environment overrides A4L_CONFIG_DIR, A4L_RUNTIME_DIR and A4L_EXPORT_DIR are respected for isolated instances.
            </div>
          </Panel>

          <Panel className="p-5">
            <PanelHeader eyebrow="Linux integration" title="Service & Privileges" icon={Shield} />
            <div className="mt-4 space-y-3 text-[12px] leading-relaxed text-mist">
              <div className="grid grid-cols-2 gap-2">
                <div className="rounded-xl border border-line/70 bg-[#080d15]/55 px-3 py-2.5">
                  <div className="eyebrow text-[9px] text-fog/70">Init system</div>
                  <div className="mt-1.5 text-[12.5px] font-medium text-snow">{overview?.systemd_user ? "systemd user session" : overview?.init_system ?? "—"}</div>
                </div>
                <div className="rounded-xl border border-line/70 bg-[#080d15]/55 px-3 py-2.5">
                  <div className="eyebrow text-[9px] text-fog/70">D-Bus service</div>
                  <div className="mt-1.5 mono text-[11px] font-medium text-snow">org.asio4linux.Engine</div>
                </div>
              </div>
              <p>
                The engine runs as an unprivileged daemon in your user session. A systemd user unit (<span className="mono text-mist">asio4linux-engine.service</span>) can start it with your desktop session; the installer enables it when you run <span className="mono text-mist">./scripts/install.sh --user</span>.
              </p>
              <p className="text-fog">
                Real-time priority is requested from RTKit per audio thread. If RTKit is unavailable, the engine tries <span className="mono text-mist">sched_setscheduler(SCHED_FIFO)</span> and otherwise runs under the standard scheduler and reports it honestly. No component of ASIO4LINUX requires or installs a setuid helper.
              </p>
              <div className="flex flex-wrap gap-2">
                <Button variant="secondary" size="sm" icon={Monitor} onClick={() => setPage("diagnostics")}>
                  Open Optimisation Audit
                </Button>
              </div>
            </div>
          </Panel>

          <Panel className="p-5">
            <PanelHeader eyebrow="About" title="ASIO4LINUX" icon={Server} />
            {overview ? (
              <div className="mt-4 space-y-2 text-[12px]">
                <AboutRow k="Application version" v={overview.app_version} />
                <AboutRow k="Protocol version" v={`v${overview.protocol_version}`} />
                <AboutRow k="Daemon" v={`PID ${overview.daemon_pid}`} />
                <AboutRow k="Daemon started" v={fmtDate(overview.daemon_started_at)} />
                <AboutRow k="Configuration" v={overview.config_dir} mono />
              </div>
            ) : null}
            <p className="mt-4 text-[11.5px] leading-relaxed text-fog">
              A native Linux low-latency audio engine and control centre built with Rust, native PipeWire, ALSA and JACK integration, Rubato resampling, and a Tauri 2 + React interface. ASIO4LINUX does not emulate or wrap Windows ASIO; it exposes professional low-latency workflows on top of the Linux audio stack.
            </p>
            <div className="mt-3 flex flex-wrap gap-1.5">
              <Badge tone="azure">Rust engine</Badge>
              <Badge tone="mint">PipeWire</Badge>
              <Badge tone="cyan">ALSA Direct</Badge>
              <Badge tone="violet">JACK</Badge>
              <Badge tone="amber">Rubato SRC</Badge>
              <Badge tone="slate">Tauri 2 · React</Badge>
            </div>
            <div className="mt-4 flex items-start gap-2 rounded-xl border border-line/70 bg-[#080d15]/55 p-3 text-[11px] leading-relaxed text-fog">
              <Copy size={12} className="mt-0.5 shrink-0" />
              <span>Latency figures labelled “estimated” are configuration estimates. Values labelled “reported” come from the active backend while the engine is running. Neither is a laboratory measurement of converter latency.</span>
            </div>
          </Panel>
        </div>
      </div>
    </div>
  );
}

function PrefToggle({ icon: Icon, title, description, checked, onChange }: { icon: React.ElementType; title: string; description: string; checked: boolean; onChange: (v: boolean) => void }) {
  return (
    <div className="flex items-start justify-between gap-4 rounded-xl border border-line/70 bg-[#080d15]/55 px-4 py-3.5">
      <div className="flex min-w-0 items-start gap-2.5">
        <span className="mt-0.5 grid h-8 w-8 shrink-0 place-items-center rounded-lg border border-line2/60 bg-panel3/60 text-mist"><Icon size={15} /></span>
        <div className="min-w-0">
          <div className="text-[12.5px] font-semibold text-snow">{title}</div>
          <p className="mt-1 text-[11.5px] leading-relaxed text-fog">{description}</p>
        </div>
      </div>
      <div className="pt-1"><Toggle checked={checked} onChange={onChange} label={title} /></div>
    </div>
  );
}

function AboutRow({ k, v, mono }: { k: string; v: string; mono?: boolean }) {
  return (
    <div className="flex items-center justify-between gap-3">
      <span className="text-fog">{k}</span>
      <span className={cls("truncate text-right text-mist", mono ? "mono text-[10.5px]" : "mono text-[11.5px]")} title={v}>{v}</span>
    </div>
  );
}
