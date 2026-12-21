import {
  Activity,
  AlertTriangle,
  ArrowRight,
  AudioLines,
  CheckCircle2,
  Clock,
  Cpu,
  Gauge,
  History,
  Info,
  Layers,
  Lock,
  LockOpen,
  Play,
  Power,
  Radio,
  ShieldCheck,
  Square,
  Waypoints,
  Zap,
} from "lucide-react";
import { useMemo } from "react";
import {
  Badge,
  Button,
  EmptyState,
  InfoBanner,
  LevelMeter,
  LinearBar,
  Panel,
  PanelHeader,
  ProgressRing,
  StatusPill,
  Toggle,
  ampToMeter,
  toneForHealth,
  toneForStatus,
} from "../components/ui";
import { deviceIcon } from "../components/DeviceBits";
import { findDevice, selectedDevices } from "../lib/configOps";
import {
  aggregationLabel,
  backendShort,
  cls,
  clockModeLabel,
  engineStatusLabel,
  fmtMs,
  fmtPpm,
  fmtRate,
  fmtUptime,
  fmtDb,
  healthLabel,
  linearToDb,
  toneForXrun,
  xrunLabel,
} from "../lib/format";
import { hasPendingChanges, useApp } from "../lib/store";

function FlowConnector({ active }: { active: boolean }) {
  return (
    <div className="relative hidden h-full w-[54px] shrink-0 items-center justify-center md:flex">
      <svg width="54" height="20" viewBox="0 0 54 20" fill="none" className="overflow-visible">
        <defs>
          <linearGradient id="flowgrad" x1="0" x2="54" y1="0" y2="0" gradientUnits="userSpaceOnUse">
            <stop stopColor={active ? "#39d69a" : "#31435e"} stopOpacity="0.2" />
            <stop offset="0.5" stopColor={active ? "#4f8dff" : "#31435e"} />
            <stop offset="1" stopColor={active ? "#39d69a" : "#31435e"} stopOpacity="0.2" />
          </linearGradient>
        </defs>
        <path d="M1 10H45" stroke="url(#flowgrad)" strokeWidth="1.6" />
        {active ? <path d="M2 10H48" stroke="#78a9ff" strokeWidth="2" className="flow-line" strokeLinecap="round" opacity="0.8" /> : null}
        <path d="M43 5.5L49 10L43 14.5" stroke={active ? "#78a9ff" : "#3c4f6b"} strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />
      </svg>
    </div>
  );
}

function FlowDeviceRow({
  icon: Icon,
  title,
  subtitle,
  badge,
  tone = "slate",
  meter,
}: {
  icon: React.ElementType;
  title: string;
  subtitle: string;
  badge: string;
  tone?: "slate" | "azure" | "mint" | "amber" | "rose" | "cyan" | "violet";
  meter?: { peak: number; rms: number; hold: number };
}) {
  return (
    <div className="group rounded-xl border border-line/70 bg-[#0a1019]/70 px-3 py-2.5 transition hover:border-line2">
      <div className="flex items-center gap-2.5">
        <div className="grid h-8 w-8 shrink-0 place-items-center rounded-lg border border-line2/60 bg-panel3/70 text-mist">
          <Icon size={15} strokeWidth={2} />
        </div>
        <div className="min-w-0 flex-1">
          <div className="truncate text-[12.5px] font-medium text-snow">{title}</div>
          <div className="mt-0.5 truncate text-[11px] text-fog">{subtitle}</div>
        </div>
        <Badge tone={tone}>{badge}</Badge>
      </div>
      {meter ? (
        <div className="mt-2">
          <LevelMeter peak={meter.peak} rms={meter.rms} hold={meter.hold} />
        </div>
      ) : null}
    </div>
  );
}

function MiniStat({
  label,
  value,
  sub,
  icon: Icon,
  tone = "azure",
}: {
  label: string;
  value: string;
  sub?: string;
  icon: React.ElementType;
  tone?: "azure" | "mint" | "amber" | "rose" | "cyan" | "violet";
}) {
  const toneMap = {
    azure: "text-azure2 border-[#274b85]/50 bg-[#10203a]/70",
    mint: "text-mint border-[#1a5b49]/50 bg-[#0a2a22]/70",
    amber: "text-amber border-[#6b4b1b]/50 bg-[#2c200d]/70",
    rose: "text-rose border-[#74283a]/50 bg-[#2e1019]/70",
    cyan: "text-cyanish border-[#1a5169]/50 bg-[#0a2230]/70",
    violet: "text-violet border-[#4c3880]/50 bg-[#1c1433]/70",
  };
  return (
    <div className="panel flex items-center gap-3.5 px-4 py-3.5">
      <div className={cls("grid h-10 w-10 shrink-0 place-items-center rounded-xl border", toneMap[tone])}>
        <Icon size={18} strokeWidth={2} />
      </div>
      <div className="min-w-0">
        <div className="eyebrow text-[9.5px]">{label}</div>
        <div className="mono mt-1 truncate text-[18px] font-semibold leading-none text-snow">{value}</div>
        {sub ? <div className="mt-1.5 truncate text-[11px] text-fog">{sub}</div> : null}
      </div>
    </div>
  );
}

export function Dashboard() {
  const { telemetry: t, config, devices, xruns, setPage, toggleEngine, busy, draft, startEngine, stopEngine } = useApp();
  const dirty = hasPendingChanges({ draft, config });
  const running = t.status === "running";
  const starting = busy?.startsWith("Starting") || busy?.startsWith("Applying") || t.status === "starting";
  const active = running || t.status === "starting";

  const inputDevs = selectedDevices(config, devices, "input");
  const outputDevs = selectedDevices(config, devices, "output");
  const virtualIns = config.virtual_devices.filter((v) => v.enabled && v.kind === "input");
  const virtualOuts = config.virtual_devices.filter((v) => v.enabled && v.kind === "output");
  const activeRoutes = config.routing.connections.filter((r) => r.enabled).length;
  const inMeters = useMemo(() => new Map(t.input_meters.map((m) => [m.id, m])), [t.input_meters]);
  const outMeters = useMemo(() => new Map(t.output_meters.map((m) => [m.id, m])), [t.output_meters]);

  const rate = t.sample_rate ?? config.sample_rate;
  const buffer = t.buffer_frames ?? config.buffer_frames;
  const periods = t.periods ?? config.periods;
  const healthScore = t.health === "healthy" ? 100 : t.health === "degraded" ? 64 : t.health === "critical" ? 22 : 0;
  const healthColor = t.health === "healthy" ? "#39d69a" : t.health === "degraded" ? "#ffb454" : t.health === "critical" ? "#ff607d" : "#3b4b63";
  const healthTone = toneForHealth[t.health] ?? "slate";
  const recentEvents = xruns.slice(-5).reverse();
  const rt = t.realtime;
  const clockCritical = t.aggregation.mode === "async_resampled" && !t.aggregation.locked;
  const clockDrift = t.clocks.length ? Math.max(...t.clocks.map((c) => Math.abs(c.drift_ppm))) : 0;
  const showWarnings = running && (t.warnings.length > 0 || !!t.last_error || t.recovering);
  const firstWarn = t.last_error ?? t.warnings[0] ?? (t.recovering ? `Automatic recovery in progress (attempt ${t.recovery_attempt}).` : null);

  const primaryAction = () => {
    if (active) void stopEngine();
    else void startEngine();
  };

  return (
    <div className="mx-auto max-w-[1500px] space-y-5 fade-in">
      {/* Hero row */}
      <div className="grid grid-cols-12 gap-5">
        <Panel className="relative col-span-12 overflow-hidden p-6 xl:col-span-8">
          <div className="blueprint pointer-events-none absolute inset-0 opacity-50" />
          <div className="pointer-events-none absolute -left-24 -top-28 h-72 w-72 rounded-full bg-azure/20 blur-[90px]" />
          <div className="relative flex flex-col gap-6 lg:flex-row lg:items-center">
            <button
              className={cls(
                "engine-orb shrink-0 self-start lg:self-center",
                t.status === "error" ? "error" : active ? "on" : "off",
                busy && "pointer-events-none opacity-80",
              )}
              onClick={() => void toggleEngine()}
              disabled={!!busy}
              aria-label={active ? "Stop audio engine" : "Start audio engine"}
              title={active ? "Click to stop the engine" : "Click to start the engine"}
            >
              <span className="halo" />
              <span className="halo two" />
              <span className="ring" />
              <span className="core">
                {busy && active ? <Activity size={32} className="spin-slow" /> : <Power size={34} strokeWidth={2.2} />}
              </span>
            </button>

            <div className="min-w-0 flex-1">
              <div className="eyebrow mb-2 flex flex-wrap items-center gap-2">
                <span>Audio Engine Console</span>
                <span className="text-fog/40">/</span>
                <span className="text-azure2">{backendShort(t.backend ?? config.backend)}</span>
              </div>
              <div className="flex flex-wrap items-center gap-3">
                <h2 className="text-[30px] font-semibold leading-none tracking-[-0.03em] text-snow">{engineStatusLabel(t.status)}</h2>
                <StatusPill tone={toneForStatus[t.status]} pulse={running} className="translate-y-[-1px]">
                  {t.status === "running" ? "Live" : t.status === "stopped" ? "Standby" : t.status === "error" ? "Attention" : "Busy"}
                </StatusPill>
                {dirty ? <Badge tone="amber">Pending changes</Badge> : null}
              </div>
              <p className="mt-3 max-w-[590px] text-[13px] leading-relaxed text-mist">
                {running
                  ? `Real-time audio is flowing through ${backendShort(t.backend)} at ${fmtRate(rate)} with a ${buffer}-frame period. The routing matrix has ${activeRoutes} active connection${activeRoutes === 1 ? "" : "s"}.`
                  : t.status === "error"
                    ? t.last_error ?? "The engine stopped because of an error. Review the diagnostics, fix the cause, then start it again."
                    : `The engine is ready. Starting it opens ${config.output_devices.length + inputDevs.length} hardware path${config.output_devices.length + inputDevs.length === 1 ? "" : "s"} with ${activeRoutes} routed connection${activeRoutes === 1 ? "" : "s"} at ${fmtRate(rate)} / ${buffer} frames.`}
              </p>
              <div className="mt-5 flex flex-wrap items-center gap-2.5">
                <Button
                  variant={active ? "secondary" : "primary"}
                  size="lg"
                  icon={active ? Square : Play}
                  loading={starting || busy?.startsWith("Stopping")}
                  disabled={!!busy || configsEqualStatus(t.status, "stopping")}
                  onClick={primaryAction}
                >
                  {active ? "Stop Engine" : dirty ? "Apply & Start Engine" : "Start Engine"}
                </Button>
                <Button variant="ghost" size="lg" icon={Activity} onClick={() => setPage("performance")}>
                  Performance Monitor
                </Button>
                {t.status === "error" ? (
                  <Button variant="outline" size="lg" icon={ShieldCheck} onClick={() => setPage("diagnostics")}>
                    Open Diagnostics
                  </Button>
                ) : null}
              </div>
              <div className="mt-5 flex flex-wrap items-center gap-x-4 gap-y-1.5 text-[11.5px] text-fog">
                <span className="inline-flex items-center gap-1.5">
                  <Zap size={12} className={rt.active ? "text-mint" : "text-fog/70"} />
                  {rt.active ? `Real-time ${rt.policy}${rt.priority > 0 ? ` · priority ${rt.priority}` : ""}` : "Standard scheduling (no RT priority)"}
                </span>
                <span className="inline-flex items-center gap-1.5">
                  <Clock size={12} className={clockCritical ? "text-rose" : t.aggregation.locked ? "text-mint" : "text-fog/70"} />
                  {aggregationLabel(t.aggregation.mode)}
                  {t.aggregation.mode === "async_resampled" ? (clockCritical ? " · not locked" : " · clock locked") : ""}
                </span>
                {running ? (
                  <span className="inline-flex items-center gap-1.5">
                    <span className="live-dot text-mint" /> Uptime {fmtUptime(t.uptime_secs)}
                  </span>
                ) : null}
              </div>
            </div>

          </div>
        </Panel>

        {/* Health card */}
        <Panel className="col-span-12 flex flex-col p-5 xl:col-span-4">
          <PanelHeader eyebrow="Status" title="Engine Health" actions={<StatusPill tone={healthTone}>{healthLabel(t.health)}</StatusPill>} />
          <div className="mt-4 flex items-center gap-5">
            <ProgressRing value={healthScore} size={104} stroke={8} color={healthColor}>
              <div className="text-center">
                <div className="mono text-[24px] font-semibold leading-none text-snow">{healthScore}</div>
                <div className="eyebrow mt-1 text-[8.5px] text-fog/70">Score</div>
              </div>
            </ProgressRing>
            <div className="min-w-0 text-[12.5px] leading-relaxed text-mist">
              {t.health === "healthy" ? (
                <>All monitored subsystems are nominal. Real-time scheduling is active, clocks are locked and no dropouts have been detected.</>
              ) : t.health === "degraded" ? (
                <>The engine is running, but at least one risk factor is present{t.dropouts > 0 ? ` (${t.dropouts} dropout${t.dropouts === 1 ? "" : "s"} recorded)` : ""}. Review the items below or run the optimisation audit.</>
              ) : t.health === "critical" ? (
                <>The engine requires attention. {t.last_error ?? (clockCritical ? "Clock synchronisation is not reliable." : "Check the diagnostics for details.")}</>
              ) : (
                <>The engine is stopped. The score becomes live once audio is running.</>
              )}
            </div>
          </div>
          <div className="mt-5 space-y-2">
            <HealthRow
              icon={rt.active ? Lock : LockOpen}
              label="Real-time scheduling"
              value={running ? (rt.active ? `${rt.policy}${rt.priority > 0 ? ` · ${rt.priority}` : ""}` : "Inactive") : rt.rtkit_available ? "RTKit available" : "Not active"}
              tone={running ? (rt.active ? "mint" : "amber") : rt.rtkit_available ? "azure" : "slate"}
            />
            <HealthRow
              icon={Layers}
              label="Clock synchronisation"
              value={clockCritical ? "Not locked" : running ? "Synchronised" : aggregationLabel(t.aggregation.mode)}
              tone={clockCritical ? "rose" : running ? "mint" : "slate"}
            />
            <HealthRow
              icon={History}
              label="Dropouts this session"
              value={running ? `${t.dropouts} · ${t.xruns} XRUN / ${t.underruns} under / ${t.overruns} over` : "No active session"}
              tone={t.dropouts > 0 ? "amber" : running ? "mint" : "slate"}
            />
          </div>
          <div className="mt-auto pt-4">
            <Button variant="outline" size="sm" icon={ShieldCheck} className="w-full justify-center" onClick={() => setPage("diagnostics")}>
              Run Optimisation Audit
            </Button>
          </div>
        </Panel>
      </div>

      {showWarnings && firstWarn ? (
        <InfoBanner
          tone={t.recovering ? "amber" : t.last_error ? "rose" : "amber"}
          icon={t.recovering ? Info : AlertTriangle}
          title={t.recovering ? `Recovering automatically · attempt ${t.recovery_attempt}` : "Engine notices"}
          action={
            <Button variant="outline" size="sm" onClick={() => setPage("diagnostics")}>
              Details
            </Button>
          }
        >
          {firstWarn}
          {t.warnings.length > 1 ? <span className="text-fog"> (+{t.warnings.length - 1} more)</span> : null}
        </InfoBanner>
      ) : null}

      {/* Stat tiles */}
      <div className="grid grid-cols-2 gap-4 lg:grid-cols-4">
        <MiniStat
          icon={Gauge}
          label="Sample rate"
          value={fmtRate(rate)}
          sub={`${periods} hardware period${periods === 1 ? "" : "s"} · ${(1000 * buffer) / rate < 1 ? `${((1000 * buffer) / rate).toFixed(2)} ms` : `${((1000 * buffer) / rate).toFixed(1)} ms`} per block`}
          tone="azure"
        />
        <MiniStat
          icon={Clock}
          label="Latency estimate"
          value={fmtMs(t.estimated_roundtrip_latency_ms, 1)}
          sub={
            running && (t.reported_input_latency_ms !== null || t.reported_output_latency_ms !== null)
              ? `Reported: in ${fmtMs(t.reported_input_latency_ms, 1)} · out ${fmtMs(t.reported_output_latency_ms, 1)}`
              : `In ${fmtMs(t.estimated_input_latency_ms, 1)} · Out ${fmtMs(t.estimated_output_latency_ms, 1)}`
          }
          tone="cyan"
        />
        <MiniStat
          icon={Cpu}
          label="Engine load"
          value={running ? `${t.dsp_load_percent.toFixed(1)}%` : "—"}
          sub={running ? `DSP path · process CPU ${t.cpu_load_percent.toFixed(1)}%` : "DSP and CPU load appear when running"}
          tone={t.dsp_load_percent > 70 ? "amber" : "mint"}
        />
        <MiniStat
          icon={Waypoints}
          label="Routing"
          value={`${activeRoutes} active`}
          sub={`${t.total_sources} sources → ${t.total_destinations} destinations`}
          tone="violet"
        />
      </div>

      {/* Signal flow */}
      <Panel className="p-5">
        <PanelHeader
          eyebrow="Current configuration"
          title="Signal Path"
          subtitle="Selected hardware and virtual audio paths. Live channel meters appear while the engine is running."
          icon={Waypoints}
          actions={
            <>
              <Button variant="ghost" size="sm" icon={AudioLines} onClick={() => setPage("devices")}>
                Audio Devices
              </Button>
              <Button variant="secondary" size="sm" icon={ArrowRight} onClick={() => setPage("routing")}>
                Open Routing Matrix
              </Button>
            </>
          }
        />
        <div className="mt-5 flex flex-col items-stretch gap-3 lg:flex-row lg:items-stretch">
          {/* Sources */}
          <div className="min-w-0 flex-1 rounded-2xl border border-line/70 bg-[#080d15]/55 p-3.5">
            <div className="mb-3 flex items-center justify-between">
              <div className="flex items-center gap-2">
                <span className="grid h-6 w-6 place-items-center rounded-md border border-[#1a5b49]/50 bg-[#0a2a22]/70 text-mint">
                  <ArrowRight size={12} />
                </span>
                <span className="eyebrow text-[10px] text-mist">Sources</span>
              </div>
              <Badge tone="slate">{inputDevs.reduce((a, d) => a + d.input_channels, 0) + virtualIns.reduce((a, v) => a + v.channels, 0)} ch</Badge>
            </div>
            <div className="space-y-2">
              {inputDevs.map((d, i) => {
                const firstChannel = i === 0 ? 0 : inputDevs.slice(0, i).reduce((a, x) => a + x.input_channels, 0);
                const meter = running && d.input_channels > 0 ? inMeters.get(`in:${d.id}:${firstChannel}`) : undefined;
                return (
                  <FlowDeviceRow
                    key={d.id}
                    icon={deviceIcon(d.kind)}
                    title={d.name}
                    subtitle={`${d.connection}${d.manufacturer ? ` · ${d.manufacturer}` : ""} · ${d.input_channels} ch`}
                    badge={i === 0 ? "Primary" : "Aggregated"}
                    tone={i === 0 ? "mint" : "cyan"}
                    meter={meter ? { peak: meter.peak, rms: meter.rms, hold: meter.peak_hold } : undefined}
                  />
                );
              })}
              {virtualIns.map((v) => {
                const meter = running ? inMeters.get(`vin:${v.id}:0`) : undefined;
                return (
                  <FlowDeviceRow
                    key={v.id}
                    icon={Radio}
                    title={v.name}
                    subtitle={`Virtual Input · ${v.channels} ch · applications play into it`}
                    badge="Virtual"
                    tone="violet"
                    meter={meter ? { peak: meter.peak, rms: meter.rms, hold: meter.peak_hold } : undefined}
                  />
                );
              })}
              {inputDevs.length === 0 && virtualIns.length === 0 ? (
                <button
                  onClick={() => setPage("devices")}
                  className="flex w-full flex-col items-center justify-center rounded-xl border border-dashed border-line2/70 px-4 py-6 text-center transition hover:border-[#385077] hover:bg-panel3/40"
                >
                  <span className="text-[12.5px] font-medium text-mist">No audio sources selected</span>
                  <span className="mt-1 text-[11.5px] text-fog">Choose an input device or add a virtual input</span>
                </button>
              ) : null}
            </div>
          </div>

          <FlowConnector active={running && activeRoutes > 0} />

          {/* Routing core */}
          <div className="flex flex-col items-center justify-center rounded-2xl border border-[#274b85]/50 bg-gradient-to-b from-[#0f1e38]/80 to-[#0a111d]/80 px-4 py-4 text-center lg:w-[200px]">
            <div className="relative grid h-[68px] w-[68px] place-items-center rounded-2xl border border-[#3b62a4]/60 bg-[#10203a] text-azure2 shadow-[0_0_36px_-8px_rgba(79,141,255,0.65)]">
              <Waypoints size={28} strokeWidth={1.8} />
              {running ? <span className="absolute -right-1 -top-1 h-2.5 w-2.5 rounded-full bg-mint shadow-[0_0_10px_2px_rgba(57,214,154,0.7)]" /> : null}
            </div>
            <div className="mono mt-3 text-[21px] font-semibold leading-none text-snow">{activeRoutes}</div>
            <div className="eyebrow mt-1.5 text-[9px] text-fog/70">Active routes</div>
            <div className="mt-3 flex items-center gap-1.5 text-[11px] text-fog">
              <span className="mono text-mist">{t.total_sources}</span> sources
              <ArrowRight size={11} />
              <span className="mono text-mist">{t.total_destinations}</span> destinations
            </div>
            <div className="mt-4 grid grid-cols-4 gap-1">
              {Array.from({ length: 16 }).map((_, i) => (
                <span
                  key={i}
                  className={cls(
                    "h-1.5 w-4 rounded-full transition-colors",
                    i < Math.min(16, activeRoutes) ? "bg-azure/80 shadow-[0_0_8px_rgba(79,141,255,0.6)]" : "bg-panel3",
                  )}
                />
              ))}
            </div>
            {activeRoutes === 0 ? <div className="mt-3 text-[11px] leading-snug text-amber/90">No routes yet — output will be silent</div> : null}
          </div>

          <FlowConnector active={running && activeRoutes > 0} />

          {/* Destinations */}
          <div className="min-w-0 flex-1 rounded-2xl border border-line/70 bg-[#080d15]/55 p-3.5">
            <div className="mb-3 flex items-center justify-between">
              <div className="flex items-center gap-2">
                <span className="grid h-6 w-6 place-items-center rounded-md border border-[#274b85]/60 bg-[#10203a]/80 text-azure2">
                  <ArrowRight size={12} />
                </span>
                <span className="eyebrow text-[10px] text-mist">Destinations</span>
              </div>
              <Badge tone="slate">{outputDevs.reduce((a, d) => a + d.output_channels, 0) + virtualOuts.reduce((a, v) => a + v.channels, 0)} ch</Badge>
            </div>
            <div className="space-y-2">
              {outputDevs.map((d, i) => {
                const firstChannel = i === 0 ? 0 : outputDevs.slice(0, i).reduce((a, x) => a + x.output_channels, 0);
                const meter = running && d.output_channels > 0 ? outMeters.get(`out:${d.id}:${firstChannel}`) : undefined;
                return (
                  <FlowDeviceRow
                    key={d.id}
                    icon={deviceIcon(d.kind)}
                    title={d.name}
                    subtitle={`${d.connection}${d.manufacturer ? ` · ${d.manufacturer}` : ""} · ${d.output_channels} ch`}
                    badge={i === 0 ? "Primary" : "Aggregated"}
                    tone={i === 0 ? "azure" : "cyan"}
                    meter={meter ? { peak: meter.peak, rms: meter.rms, hold: meter.peak_hold } : undefined}
                  />
                );
              })}
              {virtualOuts.map((v) => {
                const meter = running ? outMeters.get(`vout:${v.id}:0`) : undefined;
                return (
                  <FlowDeviceRow
                    key={v.id}
                    icon={Radio}
                    title={v.name}
                    subtitle={`Virtual Output · ${v.channels} ch · applications record from it`}
                    badge="Virtual"
                    tone="violet"
                    meter={meter ? { peak: meter.peak, rms: meter.rms, hold: meter.peak_hold } : undefined}
                  />
                );
              })}
              {outputDevs.length === 0 && virtualOuts.length === 0 ? (
                <button
                  onClick={() => setPage("devices")}
                  className="flex w-full flex-col items-center justify-center rounded-xl border border-dashed border-line2/70 px-4 py-6 text-center transition hover:border-[#385077] hover:bg-panel3/40"
                >
                  <span className="text-[12.5px] font-medium text-mist">No output destinations</span>
                  <span className="mt-1 text-[11.5px] text-fog">Choose an output device or add a virtual output</span>
                </button>
              ) : null}
            </div>
          </div>
        </div>
        <div className="mt-4 flex flex-wrap items-center gap-x-5 gap-y-1 text-[11px] text-fog">
          <span className="inline-flex items-center gap-1.5">
            <CheckCircle2 size={12} className="text-mint" /> {inputDevs.filter((d) => d.backend === "pipewire").length > 0 || config.backend !== "alsa" ? "PipeWire graph clock" : "ALSA direct clock"}
          </span>
          <span className="inline-flex items-center gap-1.5">
            <Radio size={12} className="text-violet" /> {virtualIns.length + virtualOuts.length} virtual device{virtualIns.length + virtualOuts.length === 1 ? "" : "s"} configured
          </span>
          <span className="inline-flex items-center gap-1.5">
            <Lock size={12} className="text-azure2" /> {fmtRate(rate)} · {buffer}-frame period · {periods} period{periods === 1 ? "" : "s"}
          </span>
        </div>
      </Panel>

      {/* Bottom row */}
      <div className="grid grid-cols-12 gap-5">
        <Panel className="col-span-12 p-5 lg:col-span-7">
          <PanelHeader
            eyebrow="Session history"
            title="Recent XRUN & Engine Events"
            icon={History}
            actions={
              <Button variant="ghost" size="sm" icon={ArrowRight} onClick={() => setPage("performance")}>
                Full history
              </Button>
            }
          />
          <div className="mt-4">
            {recentEvents.length === 0 ? (
              <div className="flex items-center gap-3 rounded-xl border border-line/70 bg-[#080d15]/60 px-4 py-4">
                <div className="grid h-9 w-9 place-items-center rounded-xl border border-[#1a5b49]/50 bg-[#0a2a22]/70 text-mint">
                  <CheckCircle2 size={17} />
                </div>
                <div>
                  <div className="text-[12.5px] font-medium text-snow">{running ? "Clean session so far" : "No events recorded"}</div>
                  <div className="mt-0.5 text-[11.5px] text-fog">
                    {running ? "No XRUNs, underruns, overruns or disconnects have been detected since the engine started." : "Start the engine and play audio; XRUN and recovery events will be listed here."}
                  </div>
                </div>
              </div>
            ) : (
              <div className="space-y-1.5">
                {recentEvents.map((e) => (
                  <div key={e.seq} className="flex items-center gap-3 rounded-xl border border-line/60 bg-[#080d15]/60 px-3 py-2.5">
                    <Badge tone={toneForXrun(e.kind)} className="w-[86px] justify-center">
                      {xrunLabel(e.kind)}
                    </Badge>
                    <div className="min-w-0 flex-1">
                      <div className="truncate text-[12px] text-mist">{e.message}</div>
                      <div className="mt-0.5 truncate text-[10.5px] text-fog">
                        {e.device_name ?? "Engine"} · {new Date(e.timestamp).toLocaleTimeString()}
                        {e.engine_time_secs !== null ? ` · at ${e.engine_time_secs.toFixed(2)} s` : ""}
                      </div>
                    </div>
                  </div>
                ))}
              </div>
            )}
          </div>
        </Panel>

        <Panel className="col-span-12 p-5 lg:col-span-5">
          <PanelHeader
            eyebrow="Clocking"
            title="Clock Synchronisation"
            icon={Clock}
            actions={
              <StatusPill tone={!running ? "slate" : clockCritical ? "rose" : "mint"}>{!running ? "Standby" : clockCritical ? "Not locked" : "Locked"}</StatusPill>
            }
          />
          <div className="mt-4 space-y-2">
            {running && t.clocks.length > 0 ? (
              t.clocks.map((c, i) => (
                <div key={`${c.device_id}-${c.role}-${i}`} className="rounded-xl border border-line/70 bg-[#080d15]/60 px-3 py-2.5">
                  <div className="flex items-center gap-2.5">
                    <span
                      className={cls(
                        "grid h-7 w-7 shrink-0 place-items-center rounded-lg border",
                        c.locked ? "border-[#1a5b49]/50 bg-[#0a2a22]/70 text-mint" : "border-[#74283a]/50 bg-[#2e1019]/70 text-rose",
                      )}
                    >
                      {c.locked ? <Lock size={13} /> : <LockOpen size={13} />}
                    </span>
                    <div className="min-w-0 flex-1">
                      <div className="truncate text-[12.5px] font-medium text-snow">{c.device_name}</div>
                      <div className="mt-0.5 text-[10.5px] text-fog">
                        {c.role === "input" ? "Input" : "Output"} · {clockModeLabel(c.mode)}
                      </div>
                    </div>
                    <div className="text-right">
                      <div className="mono text-[11.5px] text-mist">{fmtPpm(c.drift_ppm)}</div>
                      {c.ring_fill_percent !== null ? (
                        <div className="mono mt-0.5 text-[10px] text-fog">ring {c.ring_fill_percent.toFixed(0)}%</div>
                      ) : (
                        <div className="mono mt-0.5 text-[10px] text-fog">direct path</div>
                      )}
                    </div>
                  </div>
                </div>
              ))
            ) : (
              <div className="rounded-xl border border-dashed border-line2/70 px-4 py-5 text-center text-[12px] leading-relaxed text-fog">
                {aggregationLabel(t.aggregation.mode)}
                <br />
                {t.aggregation.notes[0] ?? "Clock synchronisation, drift and lock state are reported live once the engine is running."}
              </div>
            )}
          </div>
          {t.aggregation.notes.length > 1 ? (
            <p className="mt-3 text-[11.5px] leading-relaxed text-fog">{t.aggregation.notes[t.aggregation.notes.length - 1]}</p>
          ) : null}
        </Panel>
      </div>
    </div>
  );
}

function HealthRow({
  icon: Icon,
  label,
  value,
  tone,
}: {
  icon: React.ElementType;
  label: string;
  value: string;
  tone: "slate" | "azure" | "mint" | "amber" | "rose" | "violet" | "cyan";
}) {
  const colors = {
    slate: "border-line2/70 bg-panel3/60 text-fog",
    azure: "border-[#274b85]/60 bg-[#10203a]/70 text-azure2",
    mint: "border-[#1a5b49]/60 bg-[#0a2a22]/70 text-mint",
    amber: "border-[#6b4b1b]/60 bg-[#2c200d]/70 text-amber",
    rose: "border-[#74283a]/60 bg-[#2e1019]/70 text-rose",
    violet: "border-[#4c3880]/60 bg-[#1c1433]/70 text-violet",
    cyan: "border-[#1a5169]/60 bg-[#0a2230]/70 text-cyanish",
  } as const;
  return (
    <div className="flex items-center gap-2.5 rounded-xl border border-line/60 bg-[#080d15]/50 px-3 py-2">
      <span className={cls("grid h-7 w-7 shrink-0 place-items-center rounded-lg border", colors[tone])}>
        <Icon size={13} />
      </span>
      <span className="text-[12px] text-fog">{label}</span>
      <span className="ml-auto truncate text-right text-[11.5px] font-medium text-mist">{value}</span>
    </div>
  );
}


// Local helper: true when the engine status is "stopping".
function configsEqualStatus(status: string, expected: string): boolean {
  return status === expected;
}
