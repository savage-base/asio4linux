import {
  Activity,
  AlertTriangle,
  CheckCircle2,
  Clock,
  Cpu,
  Gauge,
  Info,
  Layers,
  Lightbulb,
  Lock,
  Play,
  RefreshCw,
  RotateCcw,
  Save,
  Server,
  ShieldCheck,
  SlidersHorizontal,
  Timer,
  TriangleAlert,
  Zap,
} from "lucide-react";
import { useMemo } from "react";
import {
  Badge,
  Button,
  InfoBanner,
  LinearBar,
  Panel,
  PanelHeader,
  Segmented,
  Slider,
  StatusPill,
  Toggle,
  type Tone,
} from "../components/ui";
import {
  bestValidRateBuffer,
  fmtClockDomain,
  selectedDevices,
  supportedBuffers,
  supportedRates,
  switchBackend,
} from "../lib/configOps";
import {
  STANDARD_BUFFERS,
  STANDARD_RATES,
  backendLabel,
  cls,
  fmtMs,
  fmtRate,
} from "../lib/format";
import { hasPendingChanges, useApp } from "../lib/store";
import type { Backend, EngineConfig } from "../lib/types";

const BACKENDS: Backend[] = ["pipewire", "alsa", "jack"];

function backendIcon(b: Backend) {
  return b === "pipewire" ? Server : b === "alsa" ? Cpu : Zap;
}

export function EngineSettings() {
  const store = useApp();
  const { draft, config, devices, telemetry: t, setDraft, addToast, applyDraft, discardDraft, busy } = store;
  const dirty = hasPendingChanges(store);
  const running = t.status === "running";
  const report = store.draftValidation;
  const valid = !report || report.valid;
  const errors = report?.issues.filter((i) => i.severity === "error") ?? [];
  const warnings = report?.issues.filter((i) => i.severity === "warning") ?? [];
  const infos = report?.issues.filter((i) => i.severity === "info") ?? [];

  const rates = supportedRates(draft, devices);
  const buffers = supportedBuffers(draft, devices);
  const rateSupported = rates.includes(draft.sample_rate);
  const bufferSupported = buffers.includes(draft.buffer_frames);
  const best = bestValidRateBuffer(draft, devices);
  const hasDevices = draft.input_devices.length + draft.output_devices.length > 0;

  const inDevs = selectedDevices(draft, devices, "input");
  const outDevs = selectedDevices(draft, devices, "output");
  const virtualIns = draft.virtual_devices.filter((v) => v.enabled && v.kind === "input");
  const virtualOuts = draft.virtual_devices.filter((v) => v.enabled && v.kind === "output");

  const blockMs = (draft.buffer_frames / draft.sample_rate) * 1000;
  const baseDir = blockMs * draft.periods;
  const draftInputEst = inDevs.length > 0 || virtualIns.length > 0 ? baseDir : null;
  const draftOutputEst = outDevs.length > 0 || virtualOuts.length > 0 ? baseDir : null;
  const draftRoundtrip = draftInputEst === null && draftOutputEst === null ? null : (draftInputEst ?? 0) + (draftOutputEst ?? 0);

  const useLive = running && !dirty;
  const inputEst = useLive ? t.estimated_input_latency_ms : draftInputEst;
  const outputEst = useLive ? t.estimated_output_latency_ms : draftOutputEst;
  const roundtripEst = useLive ? t.estimated_roundtrip_latency_ms : draftRoundtrip;
  const maxDir = Math.max(inputEst ?? 0, outputEst ?? 0, 1);

  const clockDomains = useMemo(() => {
    const map = new Map<string, { domain: string; devices: string[]; isMaster: boolean }>();
    const masterId = draft.output_devices[0] ?? draft.input_devices[0];
    const masterDomain = masterId ? devices.devices.find((d) => d.id === masterId)?.clock_domain : undefined;
    for (const d of [...inDevs, ...outDevs]) {
      const entry = map.get(d.clock_domain) ?? { domain: d.clock_domain, devices: [], isMaster: d.clock_domain === masterDomain };
      if (!entry.devices.includes(d.name)) entry.devices.push(d.name);
      map.set(d.clock_domain, entry);
    }
    return Array.from(map.values());
  }, [draft.input_devices, draft.output_devices, devices.devices, inDevs, outDevs]);

  const updateSync = (patch: Partial<EngineConfig["sync"]>) => setDraft((cur) => ({ ...cur, sync: { ...cur.sync, ...patch } }));
  const updateRt = (patch: Partial<EngineConfig["realtime"]>) => setDraft((cur) => ({ ...cur, realtime: { ...cur.realtime, ...patch } }));

  const chooseBackend = (b: Backend) => {
    if (b === draft.backend) return;
    const info = devices.backends.find((x) => x.backend === b);
    if (info && !info.available) {
      addToast("error", `${backendLabel(b)} is not available: ${info.summary}`);
      return;
    }
    setDraft((cur) => switchBackend(cur, b, devices));
    if (draft.backend === "pipewire" && b !== "pipewire" && draft.virtual_devices.length > 0) {
      addToast("info", "Virtual devices were removed because they require PipeWire. Add them again from Virtual Devices if you switch back.");
    }
  };

  const applyFix = () => {
    if (!best) return;
    setDraft((cur) => ({ ...cur, sample_rate: best.sample_rate, buffer_frames: best.buffer_frames }));
  };

  const advice = buildAdvice(draft, t, running, dirty, rates, buffers, clockDomains.length, inputEst, outputEst);

  return (
    <div className="mx-auto max-w-[1500px] space-y-5 fade-in">
      {errors.length > 0 || warnings.length > 0 || (best && (!rateSupported || !bufferSupported)) ? (
        <div className="space-y-2">
          {best && (!rateSupported || !bufferSupported) ? (
            <InfoBanner
              tone="rose"
              icon={AlertTriangle}
              title="The selected rate / buffer is not valid for these devices"
              action={
                <Button variant="secondary" size="sm" onClick={applyFix}>
                  Use {fmtRate(best.sample_rate)} · {best.buffer_frames} frames
                </Button>
              }
            >
              {draft.sample_rate} Hz / {draft.buffer_frames} frames is not supported by every selected device. Valid rates: {rates.length ? rates.map(fmtRate).join(", ") : "none"}; valid periods: {buffers.length ? buffers.join(", ") : "none"}.
            </InfoBanner>
          ) : null}
          {errors.slice(0, 2).map((e, i) => (
            <InfoBanner key={`${e.code}-${i}`} tone="rose" icon={AlertTriangle} title="Configuration error">
              {e.message}
            </InfoBanner>
          ))}
          {warnings.slice(0, 2).map((w, i) => (
            <InfoBanner key={`${w.code}-${i}`} tone="amber" icon={AlertTriangle} title="Warning">
              {w.message}
            </InfoBanner>
          ))}
        </div>
      ) : null}

      {/* Backend */}
      <Panel className="p-5">
        <PanelHeader
          eyebrow="Signal path"
          title="Audio Backend"
          subtitle="Choose how ASIO4LINUX reaches your audio hardware. Only the PipeWire backend supports virtual devices; ALSA Direct is exclusive to the engine."
          icon={Server}
        />
        <div className="mt-4 grid grid-cols-1 gap-3 lg:grid-cols-3">
          {BACKENDS.map((b) => {
            const info = devices.backends.find((x) => x.backend === b);
            const available = info?.available ?? false;
            const active = draft.backend === b;
            const Icon = backendIcon(b);
            return (
              <button
                key={b}
                disabled={!available}
                onClick={() => chooseBackend(b)}
                className={cls(
                  "group relative overflow-hidden rounded-2xl border p-4 text-left transition-all duration-150 focus-ring disabled:opacity-45 disabled:pointer-events-none",
                  active
                    ? "border-[#3f66a8]/80 bg-gradient-to-br from-[#14284b] to-[#0b1425] shadow-[0_0_40px_-18px_rgba(79,141,255,0.85)]"
                    : "border-line/70 bg-[#080d15]/55 hover:border-line2 hover:bg-panel3/50",
                )}
              >
                <div className="flex items-start gap-3">
                  <span className={cls("grid h-10 w-10 shrink-0 place-items-center rounded-xl border", active ? "border-[#4b78c7]/70 bg-[#18325e]/80 text-azure2" : "border-line2/60 bg-panel3/60 text-fog")}>
                    <Icon size={18} />
                  </span>
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-2">
                      <span className={cls("text-[14px] font-semibold", active ? "text-snow" : "text-mist")}>{backendLabel(b)}</span>
                      {active ? <Badge tone="azure">Selected</Badge> : null}
                      <span className={cls("ml-auto inline-flex items-center gap-1.5 text-[10.5px]", available ? "text-mint" : "text-fog")}>
                        <span className={cls("h-1.5 w-1.5 rounded-full", available ? "bg-mint" : "bg-fog/40")} />
                        {available ? "Available" : "Unavailable"}
                      </span>
                    </div>
                    <p className="mt-1.5 text-[11.5px] leading-relaxed text-fog">{b === "pipewire" ? "Native PipeWire graph. Shares hardware with desktop audio, supports virtual devices and multi-device aggregation." : b === "alsa" ? "Direct kernel ALSA hardware access (hw:). Lowest-level path with exclusive device access and no hidden conversions." : "Native JACK client. Uses the JACK server (including PipeWire's JACK implementation) for clocking and system ports."}</p>
                    <div className="mono mt-2 truncate text-[10.5px] text-fog/75">{info?.summary ?? "Not detected"}</div>
                  </div>
                </div>
              </button>
            );
          })}
        </div>
      </Panel>

      <div className="grid grid-cols-12 gap-5">
        <div className="col-span-12 space-y-5 xl:col-span-8">
          {/* Sample rate & buffer */}
          <Panel className="p-5">
            <PanelHeader
              eyebrow="Clocking & block size"
              title="Sample Rate & Buffer"
              subtitle="Only combinations supported by every selected device are selectable. Disabled options are not available on the current hardware."
              icon={Timer}
              actions={<Badge tone={rateSupported && bufferSupported ? "mint" : "amber"}>{rateSupported && bufferSupported ? "Valid combination" : "Needs attention"}</Badge>}
            />
            <div className="mt-5">
              <div className="mb-2 flex items-center justify-between">
                <span className="eyebrow text-[10px] text-mist">Sample rate</span>
                <span className="text-[11px] text-fog">{rates.length ? `${rates.length} of ${STANDARD_RATES.length} rates supported` : "No rate information available"}</span>
              </div>
              <div className="grid grid-cols-3 gap-2 sm:grid-cols-6">
                {STANDARD_RATES.map((r) => {
                  const ok = rates.includes(r);
                  const active = draft.sample_rate === r;
                  return (
                    <button
                      key={r}
                      disabled={!ok}
                      onClick={() => setDraft((cur) => ({ ...cur, sample_rate: r }))}
                      title={ok ? `${r} Hz` : `${r} Hz is not supported by all selected devices`}
                      className={cls(
                        "group relative rounded-xl border px-2 py-3 text-center transition-all duration-150 focus-ring disabled:pointer-events-none",
                        active
                          ? "border-[#4b78c7]/80 bg-gradient-to-b from-[#1a335f] to-[#0f1e38] text-snow shadow-[0_0_26px_-12px_rgba(79,141,255,0.9)]"
                          : ok
                            ? "border-line/70 bg-[#080d15]/55 text-mist hover:border-line2 hover:bg-panel3/60"
                            : "border-line/50 bg-[#070b11]/40 text-fog/35",
                      )}
                    >
                      <div className="mono text-[15px] font-semibold leading-none">{r % 1000 === 0 ? r / 1000 : (r / 1000).toFixed(1)}<span className="ml-0.5 text-[10px] font-medium text-fog">kHz</span></div>
                      <div className="mt-1.5 text-[10px] text-fog">{ok ? `${(1000 * draft.buffer_frames / r).toFixed(2)} ms block` : "unsupported"}</div>
                      {active ? <span className="absolute right-2 top-2 h-1.5 w-1.5 rounded-full bg-azure2 shadow-[0_0_8px_rgba(120,169,255,0.9)]" /> : null}
                    </button>
                  );
                })}
              </div>
            </div>

            <div className="mt-6">
              <div className="mb-2 flex items-center justify-between">
                <span className="eyebrow text-[10px] text-mist">Buffer size (period / quantum, frames)</span>
                <span className="text-[11px] text-fog">{buffers.length ? `${buffers.length} of ${STANDARD_BUFFERS.length} sizes supported` : "No buffer information available"}</span>
              </div>
              <div className="grid grid-cols-4 gap-2 sm:grid-cols-8">
                {STANDARD_BUFFERS.map((b) => {
                  const ok = buffers.includes(b);
                  const active = draft.buffer_frames === b;
                  return (
                    <button
                      key={b}
                      disabled={!ok}
                      onClick={() => setDraft((cur) => ({ ...cur, buffer_frames: b }))}
                      title={ok ? `${b} frames = ${((1000 * b) / draft.sample_rate).toFixed(2)} ms at ${draft.sample_rate} Hz` : `${b} frames is not supported by all selected devices`}
                      className={cls(
                        "relative rounded-xl border px-1.5 py-3 text-center transition-all duration-150 focus-ring disabled:pointer-events-none",
                        active
                          ? "border-[#4b78c7]/80 bg-gradient-to-b from-[#1a335f] to-[#0f1e38] text-snow shadow-[0_0_26px_-12px_rgba(79,141,255,0.9)]"
                          : ok
                            ? "border-line/70 bg-[#080d15]/55 text-mist hover:border-line2 hover:bg-panel3/60"
                            : "border-line/50 bg-[#070b11]/40 text-fog/35",
                      )}
                    >
                      <div className="mono text-[14px] font-semibold leading-none">{b}</div>
                      <div className="mt-1.5 text-[9.5px] text-fog">{ok ? `${((1000 * b) / draft.sample_rate).toFixed(2)} ms` : "n/a"}</div>
                      {active ? <span className="absolute right-1.5 top-1.5 h-1.5 w-1.5 rounded-full bg-azure2 shadow-[0_0_8px_rgba(120,169,255,0.9)]" /> : null}
                    </button>
                  );
                })}
              </div>
              {buffers.includes(16) || buffers.includes(32) ? (
                <div className="mt-2 flex items-center gap-1.5 text-[11px] text-amber/90">
                  <TriangleAlert size={12} /> 16- and 32-frame periods are at the edge of what most hardware and schedulers can sustain reliably. Validate them in the Performance Monitor.
                </div>
              ) : null}
            </div>

            <div className="mt-6 flex flex-wrap items-center gap-x-8 gap-y-4 border-t border-line/60 pt-4">
              <div>
                <div className="mb-2 eyebrow text-[10px] text-mist">Hardware periods {draft.backend !== "alsa" ? <span className="font-sans normal-case tracking-normal text-fog/70">(ALSA ring depth)</span> : null}</div>
                <Segmented
                  value={draft.periods}
                  onChange={(v) => setDraft((cur) => ({ ...cur, periods: v }))}
                  options={[2, 3, 4].map((p) => ({ value: p, label: `${p} periods` }))}
                />
              </div>
              <div className="min-w-[220px] flex-1">
                <div className="flex items-center justify-between text-[11.5px]">
                  <span className="text-fog">Block duration</span>
                  <span className="mono text-mist">{blockMs.toFixed(3)} ms</span>
                </div>
                <div className="mt-2">
                  <LinearBar value={Math.min(100, (blockMs / 42.67) * 100)} tone={draft.buffer_frames <= 128 ? "mint" : draft.buffer_frames <= 512 ? "azure" : "amber"} />
                </div>
                <div className="mt-1.5 flex justify-between text-[10px] text-fog/70">
                  <span>16 fr · 0.33 ms</span>
                  <span>2048 fr · 42.7 ms @ 48 kHz</span>
                </div>
              </div>
            </div>
          </Panel>

          {/* Aggregation & clock sync */}
          <Panel className="p-5">
            <PanelHeader
              eyebrow="Multi-device"
              title="Aggregation & Clock Synchronisation"
              subtitle="Different physical devices run on independent crystal clocks. Matching sample rates do not synchronise them: ASIO4LINUX resamples asynchronous devices with Rubato and reports the measured drift and lock state."
              icon={Layers}
              actions={<Badge tone={clockDomains.length > 1 ? (draft.backend === "alsa" ? "cyan" : "azure") : "slate"}>{clockDomains.length <= 1 ? "Single clock domain" : `${clockDomains.length} clock domains`}</Badge>}
            />
            {clockDomains.length > 0 ? (
              <div className="mt-4 flex flex-wrap gap-2">
                {clockDomains.map((c) => (
                  <div key={c.domain} className="flex items-center gap-2 rounded-lg border border-line/70 bg-[#080d15]/55 px-2.5 py-1.5 text-[11px]">
                    <span className={cls("grid h-5 w-5 place-items-center rounded-md", c.isMaster ? "bg-[#12264a] text-azure2" : "bg-panel3 text-fog")}>{c.isMaster ? <Lock size={11} /> : <Clock size={11} />}</span>
                    <span className="mono text-fog">{fmtClockDomain(c.domain)}</span>
                    <span className="text-fog/40">·</span>
                    <span className="text-mist">{c.devices.join(", ")}</span>
                    {c.isMaster ? <Badge tone="azure">Master</Badge> : null}
                  </div>
                ))}
              </div>
            ) : (
              <p className="mt-4 text-[12px] text-fog">No physical devices are selected. Clock domains appear here once devices are assigned.</p>
            )}

            {draft.backend === "pipewire" ? (
              <InfoBanner tone="azure" icon={Info} className="mt-4" title="PipeWire graph clocking">
                All streams linked through the PipeWire graph share one graph clock. Devices on independent hardware clocks are resampled inside PipeWire's graph, and the engine monitors ring-buffer stability. Adaptive Rubato resampling is used by the ALSA Direct backend when aggregating independent cards.
              </InfoBanner>
            ) : draft.backend === "jack" ? (
              <InfoBanner tone="azure" icon={Info} className="mt-4" title="JACK graph clocking">
                The JACK server owns clocking, sample rate and buffer size. ASIO4LINUX registers one duplex client on the system ports; aggregation is handled inside JACK, not by combining several JACK devices.
              </InfoBanner>
            ) : (
              <div className="mt-4 space-y-4">
                <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
                  <SettingToggle
                    title="Allow asynchronous aggregation"
                    description="Permit combining devices whose hardware clock domains differ. When off, only same-card devices may be aggregated."
                    checked={draft.sync.allow_async_aggregation}
                    onChange={(v) => updateSync({ allow_async_aggregation: v })}
                  />
                  <SettingToggle
                    title="Clock drift compensation"
                    description="Adaptive, zero-allocation Rubato sinc resampling keeps asynchronous rings centred and reports lock state live."
                    checked={draft.sync.drift_compensation}
                    onChange={(v) => updateSync({ drift_compensation: v })}
                  />
                </div>
                <div className="grid grid-cols-1 gap-5 md:grid-cols-2">
                  <div>
                    <div className="flex items-center justify-between text-[12px]">
                      <span className="font-medium text-mist">Maximum drift compensation</span>
                      <span className="mono text-azure2">±{draft.sync.max_drift_ppm} ppm</span>
                    </div>
                    <Slider value={draft.sync.max_drift_ppm} min={50} max={5000} step={50} onChange={(v) => updateSync({ max_drift_ppm: v })} className="mt-2" />
                    <div className="mt-1.5 flex justify-between text-[10.5px] text-fog"><span>50 ppm · tight</span><span>Typical hardware: 10-200 ppm</span><span>5000 ppm</span></div>
                    <p className="mt-2 text-[11.5px] leading-relaxed text-fog">If a device's real drift exceeds this range, the drift lock is lost and the engine explicitly reports the aggregation as unreliable instead of hiding dropouts.</p>
                  </div>
                  <div>
                    <div className="flex items-center justify-between text-[12px]">
                      <span className="font-medium text-mist">Asynchronous ring target fill</span>
                      <span className="mono text-azure2">{draft.sync.target_fill_percent}%</span>
                    </div>
                    <Slider value={draft.sync.target_fill_percent} min={25} max={75} step={5} onChange={(v) => updateSync({ target_fill_percent: v })} className="mt-2" />
                    <div className="mt-1.5 flex justify-between text-[10.5px] text-fog"><span>25% · lowest latency</span><span>50% · balanced</span><span>75% · most jitter margin</span></div>
                    <div className="mt-3 flex items-center justify-between gap-3">
                      <span className="text-[12px] font-medium text-mist">Resampler quality</span>
                      <Segmented
                        size="sm"
                        value={draft.sync.resampler_quality}
                        onChange={(v) => updateSync({ resampler_quality: v })}
                        options={[
                          { value: "fast", label: "Fast" },
                          { value: "balanced", label: "Balanced" },
                          { value: "high", label: "High fidelity" },
                        ]}
                      />
                    </div>
                  </div>
                </div>
                <p className="text-[11.5px] leading-relaxed text-fog">
                  Higher drift limits make aggregation more tolerant of clock differences. Higher ring fill adds latency (target fill × ring capacity) but absorbs more scheduling jitter. The effective latency contribution is included in the estimate on this page.
                </p>
              </div>
            )}
          </Panel>

          {/* PipeWire graph settings */}
          {draft.backend === "pipewire" ? (
            <Panel className="p-5">
              <PanelHeader
                eyebrow="PipeWire"
                title="Graph Clock Management"
                subtitle="Keep PipeWire's graph rate and quantum aligned with the engine so latency is deterministic and no hidden graph resampling occurs."
                icon={RefreshCw}
              />
              <div className="mt-4 space-y-3">
                <SettingToggle
                  title="Manage PipeWire graph clock while the engine is running"
                  description="The engine forces graph rate and quantum through PipeWire's user-level settings metadata when it starts and restores the previous values when it stops. No root privileges are required."
                  checked={draft.pipewire.manage_clock}
                  onChange={(v) => setDraft((cur) => ({ ...cur, pipewire: { ...cur.pipewire, manage_clock: v } }))}
                />
                {devices.pipewire_clock ? (
                  <div className="grid grid-cols-2 gap-2 sm:grid-cols-4">
                    <MiniBox label="Graph rate" value={fmtRate(devices.pipewire_clock.rate)} />
                    <MiniBox label="Graph quantum" value={`${devices.pipewire_clock.quantum} fr`} />
                    <MiniBox label="Allowed quantum" value={`${devices.pipewire_clock.min_quantum}–${devices.pipewire_clock.max_quantum}`} />
                    <MiniBox label="Forced now" value={devices.pipewire_clock.forced_quantum ? `${devices.pipewire_clock.forced_rate || "auto"} Hz / ${devices.pipewire_clock.forced_quantum}` : "none"} />
                  </div>
                ) : (
                  <InfoBanner tone="amber" icon={Info}>PipeWire clock metadata is currently unavailable. Start PipeWire to manage the graph clock.</InfoBanner>
                )}
                {draft.pipewire.manage_clock && !draft.sample_rate && null}
                {devices.pipewire_clock && draft.buffer_frames < devices.pipewire_clock.min_quantum ? (
                  <InfoBanner tone="amber" icon={AlertTriangle}>A {draft.buffer_frames}-frame period is below PipeWire's configured minimum quantum ({devices.pipewire_clock.min_quantum}). Choose a larger period or raise PipeWire's clock.min-quantum.</InfoBanner>
                ) : null}
              </div>
            </Panel>
          ) : null}

          {/* Real-time */}
          <Panel className="p-5">
            <PanelHeader
              eyebrow="Scheduling"
              title="Real-time Behaviour"
              subtitle="The engine never runs as root. It asks RTKit for real-time scheduling and falls back to sched_setscheduler when the user has permission, always reporting what was actually granted."
              icon={ShieldCheck}
              actions={
                running ? (
                  <StatusPill tone={t.realtime.active ? "mint" : "amber"}>{t.realtime.active ? `${t.realtime.policy} · ${t.realtime.method}` : "Not real-time"}</StatusPill>
                ) : null
              }
            />
            <div className="mt-4 space-y-3">
              <SettingToggle
                title="Request real-time scheduling via RTKit"
                description="Recommended. RTKit promotes the audio thread without root and without permanent privilege changes. If RTKit is unavailable the engine tries direct SCHED_FIFO and otherwise reports degraded scheduling honestly."
                checked={draft.realtime.request_rtkit}
                onChange={(v) => updateRt({ request_rtkit: v })}
              />
              <div className="rounded-xl border border-line/70 bg-[#080d15]/55 px-4 py-3.5">
                <div className="flex items-center justify-between text-[12px]">
                  <span className="font-medium text-mist">Requested real-time priority</span>
                  <span className="mono text-azure2">{draft.realtime.priority}</span>
                </div>
                <Slider value={draft.realtime.priority} min={1} max={99} step={1} onChange={(v) => updateRt({ priority: v })} className="mt-2" />
                <div className="mt-1.5 flex justify-between text-[10.5px] text-fog">
                  <span>1</span>
                  <span>Typical: 70–85 for audio threads</span>
                  <span>99</span>
                </div>
                {running && t.realtime.note ? <p className="mt-2 text-[11.5px] leading-relaxed text-fog">{t.realtime.note}</p> : null}
              </div>
            </div>
          </Panel>
        </div>

        {/* Right column */}
        <div className="col-span-12 space-y-5 xl:col-span-4">
          {/* Latency */}
          <Panel className="p-5">
            <PanelHeader
              eyebrow={useLive ? "Live session" : "Configuration estimate"}
              title="Latency"
              icon={Gauge}
              actions={<Badge tone="slate">{draft.buffer_frames} fr · {draft.periods} periods</Badge>}
            />
            <div className="mt-4 flex items-end gap-2.5">
              <span className="mono text-[34px] font-semibold leading-none tracking-[-0.03em] text-snow">{fmtMs(roundtripEst, 2)}</span>
              <span className="pb-1 text-[12px] text-fog">estimated round trip</span>
            </div>
            <div className="mt-1.5 text-[11.5px] text-fog">
              {useLive ? "Includes asynchronous ring targets from the running engine." : "Buffer × periods per direction, plus asynchronous ring targets when the engine runs. Not a measurement of converter latency."}
            </div>

            <div className="mt-5 space-y-4">
              <LatencyRow label="Estimated input" value={inputEst} max={maxDir} tone="cyan" />
              <LatencyRow label="Estimated output" value={outputEst} max={maxDir} tone="azure" />
              <LatencyRow
                label="Reported by backend · input"
                value={useLive ? t.reported_input_latency_ms : null}
                max={Math.max(maxDir, t.reported_input_latency_ms ?? 0)}
                tone="mint"
                reported
              />
              <LatencyRow
                label="Reported by backend · output"
                value={useLive ? t.reported_output_latency_ms : null}
                max={Math.max(maxDir, t.reported_output_latency_ms ?? 0)}
                tone="mint"
                reported
              />
            </div>

            <div className="mt-5 space-y-2 rounded-xl border border-line/70 bg-[#080d15]/55 p-3.5 text-[11.5px] text-fog">
              <div className="flex justify-between gap-3">
                <span>Block duration</span>
                <span className="mono text-mist">{blockMs.toFixed(3)} ms</span>
              </div>
              <div className="flex justify-between gap-3">
                <span>Hardware buffer per direction</span>
                <span className="mono text-mist">{fmtMs(baseDir, 2)}</span>
              </div>
              <div className="flex justify-between gap-3">
                <span>Sample rate</span>
                <span className="mono text-mist">{fmtRate(draft.sample_rate)}</span>
              </div>
              <div className="flex justify-between gap-3">
                <span>Buffer frames / periods</span>
                <span className="mono text-mist">{draft.buffer_frames} / {draft.periods}</span>
              </div>
            </div>
            <p className="mt-3 flex items-start gap-1.5 text-[11px] leading-relaxed text-fog/85">
              <Info size={12} className="mt-0.5 shrink-0" />
              Estimates and backend-reported latency are kept separate. Reported values come from ALSA delay, PipeWire graph time or JACK port latency, and are only shown while the engine is running.
            </p>
          </Panel>

          {/* Low latency assistant */}
          <Panel className="p-5">
            <PanelHeader eyebrow="Assistant" title="Low-Latency Optimisation" icon={Lightbulb} />
            <div className="mt-4 space-y-2.5">
              {advice.map((a, i) => (
                <div key={i} className={cls("flex items-start gap-2.5 rounded-xl border px-3 py-2.5", adviceTone[a.tone])}>
                  <a.icon size={15} className={cls("mt-0.5 shrink-0", adviceIconTone[a.tone])} />
                  <div className="min-w-0">
                    <div className="text-[12px] font-semibold text-snow">{a.title}</div>
                    <div className="mt-0.5 text-[11.5px] leading-relaxed text-fog">{a.text}</div>
                  </div>
                </div>
              ))}
            </div>
            <p className="mt-3 text-[11px] leading-relaxed text-fog/80">The assistant only advises. Hardware and system settings are never changed automatically; run the audit in System Diagnostics for a full system check.</p>
          </Panel>

          {/* Apply */}
          <Panel className="p-5">
            <PanelHeader eyebrow="Deploy" title="Apply Configuration" icon={SlidersHorizontal} />
            <div className="mt-4 flex flex-col gap-2">
              {running ? (
                <Button variant="primary" size="lg" icon={RefreshCw} loading={busy !== null} disabled={!dirty || !valid || !!busy} onClick={() => void applyDraft(false)}>
                  Apply &amp; Restart Engine
                </Button>
              ) : (
                <Button variant="primary" size="lg" icon={Play} loading={busy !== null} disabled={!dirty || !valid || !!busy} onClick={() => void applyDraft(true)}>
                  Apply &amp; Start Engine
                </Button>
              )}
              <div className="grid grid-cols-2 gap-2">
                <Button variant="secondary" icon={Save} disabled={!dirty || !valid || busy !== null} onClick={() => void applyDraft(false)}>
                  {running ? "Apply only" : "Save only"}
                </Button>
                <Button variant="ghost" icon={RotateCcw} disabled={!dirty || busy !== null} onClick={() => discardDraft()}>
                  Discard
                </Button>
              </div>
              <div className="mt-1 text-center text-[11px] text-fog">
                {!dirty ? (
                  <span className="inline-flex items-center gap-1.5 text-mint"><CheckCircle2 size={12} /> {running ? "The engine is running this configuration." : "No unapplied changes."}</span>
                ) : !valid ? (
                  <span className="text-amber">Resolve the blocking issues before applying.</span>
                ) : running ? (
                  "Applying restarts the audio engine; expect a brief interruption."
                ) : (
                  "Applying saves the configuration and starts the engine."
                )}
              </div>
            </div>
          </Panel>
        </div>
      </div>

      {infos.length > 0 ? (
        <Panel className="p-5">
          <PanelHeader eyebrow="Validation notes" title="Compatibility & Clocking Notes" icon={Info} />
          <div className="mt-3 space-y-2">
            {infos.map((i, idx) => (
              <div key={idx} className="flex items-start gap-2.5 rounded-xl border border-[#274b85]/50 bg-[#0e1e38]/55 px-3.5 py-2.5 text-[12px] leading-relaxed text-mist">
                <Info size={14} className="mt-0.5 shrink-0 text-azure2" />
                {i.message}
              </div>
            ))}
          </div>
        </Panel>
      ) : null}
    </div>
  );
}

const adviceTone: Record<Tone, string> = {
  slate: "border-line/70 bg-panel/50",
  azure: "border-[#274b85]/50 bg-[#0e1e38]/55",
  mint: "border-[#1a5b49]/50 bg-[#0a2a22]/55",
  amber: "border-[#6b4b1b]/55 bg-[#2c200d]/55",
  rose: "border-[#74283a]/55 bg-[#2e1019]/55",
  violet: "border-[#4c3880]/55 bg-[#1c1433]/55",
  cyan: "border-[#1a5169]/55 bg-[#0a2230]/55",
};

const adviceIconTone: Record<Tone, string> = {
  slate: "text-mist",
  azure: "text-azure2",
  mint: "text-mint",
  amber: "text-amber",
  rose: "text-rose",
  violet: "text-violet",
  cyan: "text-cyanish",
};

function SettingToggle({ title, description, checked, onChange }: { title: string; description: string; checked: boolean; onChange: (v: boolean) => void }) {
  return (
    <div className="flex items-start justify-between gap-4 rounded-xl border border-line/70 bg-[#080d15]/55 px-4 py-3.5">
      <div className="min-w-0">
        <div className="text-[12.5px] font-semibold text-snow">{title}</div>
        <p className="mt-1 text-[11.5px] leading-relaxed text-fog">{description}</p>
      </div>
      <div className="pt-0.5">
        <Toggle checked={checked} onChange={onChange} label={title} />
      </div>
    </div>
  );
}

function MiniBox({ label, value }: { label: string; value: string }) {
  return (
    <div className="rounded-xl border border-line/70 bg-[#080d15]/55 px-3 py-2.5">
      <div className="eyebrow text-[9px] text-fog/70">{label}</div>
      <div className="mono mt-1.5 truncate text-[13px] font-semibold text-snow">{value}</div>
    </div>
  );
}

function LatencyRow({ label, value, max, tone, reported }: { label: string; value: number | null; max: number; tone: Tone; reported?: boolean }) {
  return (
    <div>
      <div className="mb-1.5 flex items-center justify-between text-[11.5px]">
        <span className="text-fog">
          {label}
          {reported ? <span className="ml-1.5 rounded border border-line/70 px-1 py-px text-[9px] uppercase tracking-wide text-fog/70">actual</span> : null}
        </span>
        <span className="mono text-mist">{fmtMs(value, 2)}</span>
      </div>
      <LinearBar value={value ?? 0} max={max || 1} tone={tone} height={6} />
    </div>
  );
}

function buildAdvice(
  draft: EngineConfig,
  t: ReturnType<typeof useApp.getState>["telemetry"],
  running: boolean,
  dirty: boolean,
  rates: number[],
  buffers: number[],
  domainCount: number,
  inputEst: number | null,
  outputEst: number | null,
): { tone: Tone; icon: React.ElementType; title: string; text: string }[] {
  const out: { tone: Tone; icon: React.ElementType; title: string; text: string }[] = [];
  const rt = t.realtime;
  const b = draft.buffer_frames;
  const live = running && !dirty;
  const dropouts = live ? t.dropouts : 0;

  if (live && dropouts > 0) {
    const next = buffers.filter((x) => x > b).sort((a, c) => a - c)[0];
    out.push({
      tone: "rose",
      icon: AlertTriangle,
      title: `${dropouts} dropout${dropouts === 1 ? "" : "s"} detected at ${b} frames`,
      text: next
        ? `Increase the period to ${next} frames (${((1000 * next) / draft.sample_rate).toFixed(2)} ms) first, then verify stability before trying smaller sizes again.`
        : "This is already the largest supported period. Check real-time scheduling, CPU load and USB power management in System Diagnostics.",
    });
  }

  if (!live) {
    out.push({
      tone: "azure",
      icon: Gauge,
      title: `Start with ${b} frames (${((1000 * b) / draft.sample_rate).toFixed(2)} ms)`,
      text: "These values are supported by the selected hardware. Validate the configuration in the Performance Monitor before relying on it for a session.",
    });
  }

  if (live ? !rt.active : !rt.rtkit_available) {
    out.push({
      tone: "amber",
      icon: ShieldCheck,
      title: "Real-time scheduling is not active",
      text: "Install and enable RTKit, or grant your user RLIMIT_RTPRIO / a SCHED_FIFO allowance. Without it, 16–128 frame periods are much more likely to drop audio, especially on desktops and laptops.",
    });
  } else if (live && rt.active) {
    out.push({
      tone: "mint",
      icon: CheckCircle2,
      title: `Real-time scheduling active (${rt.policy}${rt.priority > 0 ? `, priority ${rt.priority}` : ""})`,
      text: "The audio callback is protected from normal process scheduling contention. Continue to validate with real audio at your intended period size.",
    });
  }

  if (live && t.realtime.rtkit_available === false && rt.active) {
    out.push({
      tone: "azure",
      icon: Info,
      title: "RTKit is not available, but scheduling was granted another way",
      text: `Method: ${rt.method}. This works, but installing RTKit is recommended so permissions survive updates and do not need root configuration.`,
    });
  }

  if (b <= 32) {
    out.push({
      tone: "amber",
      icon: TriangleAlert,
      title: `${b}-frame periods are experimental`,
      text: "Very small periods depend heavily on converter latency, driver behaviour, real-time priority and a performance CPU governor. A supported period size is not a guarantee of reliable operation.",
    });
  } else if (b >= 512 && live && dropouts === 0) {
    out.push({
      tone: "azure",
      icon: Lightbulb,
      title: "You have headroom to go lower",
      text: "The current period is stable and relatively large. Once real-time scheduling is active, try one step smaller (for example 256 or 128 frames) and watch the dropout counters while playing real audio.",
    });
  } else if (b <= 128 && live && dropouts === 0 && rt.active) {
    out.push({
      tone: "mint",
      icon: CheckCircle2,
      title: "Low-latency setting is stable",
      text: `${b} frames at ${fmtRate(draft.sample_rate)} is running cleanly with real-time scheduling. Test with your most demanding session before a live event.`,
    });
  }

  if (draft.backend === "pipewire" && !draft.pipewire.manage_clock) {
    out.push({
      tone: "amber",
      icon: RefreshCw,
      title: "PipeWire graph clock management is disabled",
      text: "The engine will only start if PipeWire's graph rate and quantum already match the configuration. Enabling management keeps them aligned automatically while running.",
    });
  }

  if (draft.backend === "alsa" && domainCount > 1) {
    if (!draft.sync.allow_async_aggregation || !draft.sync.drift_compensation) {
      out.push({
        tone: "rose",
        icon: AlertTriangle,
        title: "Independent clocks cannot be combined with current sync settings",
        text: "Enable asynchronous aggregation and clock drift compensation, or remove the devices from other clock domains.",
      });
    } else {
      out.push({
        tone: "azure",
        icon: Layers,
        title: `${domainCount} independent hardware clocks`,
        text: `Aggregation relies on adaptive resampling up to ±${draft.sync.max_drift_ppm} ppm and adds ring-buffer latency (${fmtMs((inputEst ?? 0) > (outputEst ?? 0) ? inputEst : outputEst, 1)} per affected direction). Watch the drift and lock indicators in the Performance Monitor.`,
      });
    }
  }

  if (live && t.aggregation.mode === "async_resampled" && !t.aggregation.locked) {
    out.push({
      tone: "rose",
      icon: AlertTriangle,
      title: "Clock drift lock is not established",
      text: "An asynchronous device exceeds the configured compensation range or has not locked yet. Increase the drift limit only after checking the measured drift; otherwise the aggregation cannot be trusted.",
    });
  }

  if (rates.length > 0 && draft.buffer_frames <= 64) {
    out.push({
      tone: "slate",
      icon: Timer,
      title: "Real audio test recommended",
      text: "Play or record through every routed channel at this period size for several minutes. Virtual-only tests do not exercise your audio interface's converters and USB transport.",
    });
  }

  return out.slice(0, 5);
}
