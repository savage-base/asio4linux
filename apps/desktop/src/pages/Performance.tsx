import {
  Activity,
  AlertTriangle,
  ArrowDownToLine,
  ArrowUpFromLine,
  CheckCircle2,
  Clock,
  Cpu,
  Gauge,
  History,
  Info,
  Layers,
  Lock,
  LockOpen,
  Radio,
  RefreshCw,
  Server,
  Timer,
  TriangleAlert,
  Waves,
  Zap,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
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
  ampToMeter,
  toneForHealth,
  toneForStatus,
  type Tone,
} from "../components/ui";
import {
  aggregationLabel,
  backendLabel,
  backendShort,
  cls,
  clockModeLabel,
  engineStatusLabel,
  fmtMs,
  fmtPpm,
  fmtRate,
  fmtUptime,
  healthLabel,
  linearToDb,
  toneForXrun,
  xrunLabel,
} from "../lib/format";
import { useApp } from "../lib/store";
import type { ChannelMeter, ClockStatus, StreamStatus, XrunEvent } from "../lib/types";
import { useUiPrefs } from "../lib/uiPrefs";

function Sparkline({ values, color = "#4f8dff", height = 46, max = 100 }: { values: number[]; color?: string; height?: number; max?: number }) {
  const width = 280;
  if (values.length < 2) {
    return (
      <div className="flex items-center justify-center rounded-lg border border-line/60 bg-[#070c13]" style={{ height }}>
        <span className="text-[10.5px] text-fog/60">Collecting samples…</span>
      </div>
    );
  }
  const step = width / (values.length - 1);
  const pts = values.map((v, i) => {
    const x = i * step;
    const y = height - 4 - (Math.max(0, Math.min(max, v)) / max) * (height - 8);
    return `${x.toFixed(1)},${y.toFixed(1)}`;
  });
  const area = `0,${height} ${pts.join(" ")} ${width},${height}`;
  return (
    <svg viewBox={`0 0 ${width} ${height}`} className="h-full w-full" preserveAspectRatio="none" style={{ height }}>
      <defs>
        <linearGradient id={`spark-${color.replace("#", "")}`} x1="0" x2="0" y1="0" y2="1">
          <stop offset="0%" stopColor={color} stopOpacity="0.3" />
          <stop offset="100%" stopColor={color} stopOpacity="0" />
        </linearGradient>
      </defs>
      {[0.25, 0.5, 0.75].map((p) => (
        <line key={p} x1="0" x2={width} y1={height * p} y2={height * p} stroke="rgba(125,148,184,0.12)" strokeWidth="1" />
      ))}
      <polygon points={area} fill={`url(#spark-${color.replace("#", "")})`} />
      <polyline points={pts.join(" ")} fill="none" stroke={color} strokeWidth="1.7" strokeLinejoin="round" strokeLinecap="round" vectorEffect="non-scaling-stroke" />
    </svg>
  );
}

const dbScale = [0, -6, -12, -24, -36, -48, -60];

function ChannelStrip({
  meter,
  held,
  running,
  showDb,
  index,
}: {
  meter: ChannelMeter;
  held: number;
  running: boolean;
  showDb: boolean;
  index: number;
}) {
  const peak = running ? meter.peak : 0;
  const rms = running ? meter.rms : 0;
  const hold = running ? Math.max(held, meter.peak_hold) : 0;
  const peakDb = linearToDb(peak);
  const rmsDb = linearToDb(rms);
  const clipping = running && (meter.clipping || peak >= 0.999);
  return (
    <div className="flex min-w-0 flex-col items-center rounded-xl border border-line/60 bg-[#080d15]/60 px-2 pb-2.5 pt-3">
      <div className="mb-2 w-full text-center">
        <div className="truncate text-[11px] font-semibold text-snow" title={meter.name}>
          {meter.name}
        </div>
        <div className="mt-0.5 truncate text-[9.5px] text-fog/70" title={meter.device_name}>
          ch {index + 1}
        </div>
      </div>
      <div className="flex items-stretch gap-1.5">
        <div className="flex flex-col justify-between py-[1px] text-right">
          {dbScale.map((d) => (
            <span key={d} className="mono h-[10px] text-[8.5px] leading-[10px] text-fog/50">
              {d}
            </span>
          ))}
        </div>
        <div className="relative" style={{ height: 142 }}>
          <LevelMeter peak={peak} rms={rms} hold={hold} vertical height={142} width={18} active={running} />
        </div>
      </div>
      {showDb ? (
        <div className="mono mt-2 text-[9.5px] leading-none text-fog">
          <span className={cls(clipping ? "text-rose" : peakDb > -6 ? "text-amber" : "text-mist")}>{running ? `${peakDb <= -119 ? "-∞" : peakDb.toFixed(1)}` : "-∞"}</span>
          <span className="mx-0.5 text-fog/40">/</span>
          <span>{running && rmsDb > -119 ? rmsDb.toFixed(1) : "-∞"}</span>
          <span className="ml-0.5 text-[8px] text-fog/50">dB</span>
        </div>
      ) : null}
      <div className={cls("mt-1.5 h-1.5 w-1.5 rounded-full transition", clipping ? "bg-rose shadow-[0_0_8px_rgba(255,96,125,0.9)]" : running && peak > 0.001 ? "bg-mint" : "bg-panel3")} title={clipping ? "Clipping" : "Signal"} />
    </div>
  );
}

function Kpi({
  label,
  value,
  sub,
  icon: Icon,
  tone = "azure",
  badge,
}: {
  label: string;
  value: string;
  sub?: string;
  icon: React.ElementType;
  tone?: "azure" | "mint" | "amber" | "rose" | "cyan" | "violet" | "slate";
  badge?: React.ReactNode;
}) {
  const tones: Record<string, string> = {
    azure: "border-[#274b85]/60 bg-[#10203a]/70 text-azure2",
    mint: "border-[#1a5b49]/60 bg-[#0a2a22]/70 text-mint",
    amber: "border-[#6b4b1b]/60 bg-[#2c200d]/70 text-amber",
    rose: "border-[#74283a]/60 bg-[#2e1019]/70 text-rose",
    cyan: "border-[#1a5169]/60 bg-[#0a2230]/70 text-cyanish",
    violet: "border-[#4c3880]/60 bg-[#1c1433]/70 text-violet",
    slate: "border-line2/70 bg-panel3/70 text-mist",
  };
  return (
    <div className="panel flex min-w-0 flex-col gap-2.5 p-4">
      <div className="flex items-center gap-2.5">
        <span className={cls("grid h-8 w-8 shrink-0 place-items-center rounded-lg border", tones[tone])}>
          <Icon size={15} />
        </span>
        <span className="eyebrow text-[9.5px]">{label}</span>
        <span className="ml-auto">{badge}</span>
      </div>
      <div className="mono truncate text-[18px] font-semibold leading-none tracking-[-0.02em] text-snow">{value}</div>
      {sub ? <div className="truncate text-[11px] text-fog">{sub}</div> : null}
    </div>
  );
}

export function Performance() {
  const { telemetry: t, xruns, preferences, setPage } = useApp();
  const [uiPrefs] = useUiPrefs();
  const running = t.status === "running";
  const rt = t.realtime;
  const [history, setHistory] = useState<{ dsp: number[]; cpu: number[] }>({ dsp: [], cpu: [] });
  const [eventFilter, setEventFilter] = useState<"all" | "problems" | "system">("all");
  const holdRef = useRef<Map<string, { value: number; until: number }>>(new Map());
  const lastSample = useRef(0);

  useEffect(() => {
    if (!running) {
      setHistory({ dsp: [], cpu: [] });
      lastSample.current = 0;
      return;
    }
    const now = performance.now();
    if (now - lastSample.current < 120) return;
    lastSample.current = now;
    setHistory((h) => ({
      dsp: [...h.dsp.slice(-79), Math.min(100, t.dsp_load_percent)],
      cpu: [...h.cpu.slice(-79), Math.min(100, t.cpu_load_percent)],
    }));
  }, [t.dsp_load_percent, t.cpu_load_percent, running, t.uptime_secs]);

  const heldMeters = useMemo(() => {
    const now = performance.now();
    const map = holdRef.current;
    const out = new Map<string, number>();
    const touch = (m: ChannelMeter) => {
      const prev = map.get(m.id);
      let v = prev && now < prev.until ? prev.value : 0;
      let until = prev && now < prev.until ? prev.until : 0;
      if (m.peak_hold >= v) {
        v = m.peak_hold;
        until = now + uiPrefs.meterHoldMs;
      }
      if (v > 0) map.set(m.id, { value: v, until });
      else map.delete(m.id);
      out.set(m.id, v);
    };
    if (running) {
      t.input_meters.forEach(touch);
      t.output_meters.forEach(touch);
    } else {
      map.clear();
    }
    return out;
  }, [t.input_meters, t.output_meters, running, uiPrefs.meterHoldMs]);

  const healthScore = t.health === "healthy" ? 100 : t.health === "degraded" ? 64 : t.health === "critical" ? 22 : 0;
  const healthColor = t.health === "healthy" ? "#39d69a" : t.health === "degraded" ? "#ffb454" : t.health === "critical" ? "#ff607d" : "#3b4b63";
  const clockCritical = t.aggregation.mode === "async_resampled" && !t.aggregation.locked;
  const filteredEvents = xruns.filter((e) => (eventFilter === "all" ? true : eventFilter === "problems" ? ["xrun", "underrun", "overrun", "dropout", "disconnect"].includes(e.kind) : ["engine", "recovery", "startup", "clock"].includes(e.kind)));
  const recentEvents = filteredEvents.slice(-80).reverse();
  const maxCpu = Math.max(100, ...history.cpu);

  return (
    <div className="mx-auto max-w-[1500px] space-y-5 fade-in">
      {t.recovering ? (
        <InfoBanner tone="amber" icon={RefreshCw} title={`Automatic recovery in progress · attempt ${t.recovery_attempt}`}>
          The engine is trying to restore audio after a failure or device disconnection. Up to 8 attempts are made, two seconds apart. Watch this page or the dashboard for the outcome.
        </InfoBanner>
      ) : null}
      {t.warnings.length > 0 ? (
        <InfoBanner tone="amber" icon={AlertTriangle} title="Engine warnings">
          <ul className="space-y-1">
            {t.warnings.slice(0, 3).map((w, i) => (
              <li key={i}>• {w}</li>
            ))}
          </ul>
        </InfoBanner>
      ) : null}

      {/* KPI row */}
      <div className="grid grid-cols-2 gap-3.5 md:grid-cols-3 xl:grid-cols-6">
        <Kpi
          label="Engine"
          value={engineStatusLabel(t.status)}
          sub={running ? `Up ${fmtUptime(t.uptime_secs)}` : t.last_error ? "See diagnostics" : "Not processing audio"}
          icon={Activity}
          tone={running ? "mint" : t.status === "error" ? "rose" : "slate"}
          badge={<StatusPill tone={toneForStatus[t.status]} pulse={running}>{running ? "Live" : "Idle"}</StatusPill>}
        />
        <Kpi label="Backend" value={backendShort(t.backend ?? "—")} sub={t.backend ? backendLabel(t.backend) : "No active backend"} icon={Server} tone="azure" />
        <Kpi label="Rate / Buffer" value={t.sample_rate ? `${t.sample_rate % 1000 === 0 ? `${t.sample_rate / 1000} kHz` : `${(t.sample_rate / 1000).toFixed(1)} kHz`} · ${t.buffer_frames}` : "—"} sub={t.estimated_block_ms ? `${t.estimated_block_ms.toFixed(3)} ms period · ${t.periods} periods` : "No active session"} icon={Timer} tone="cyan" />
        <Kpi
          label="Latency"
          value={fmtMs(t.estimated_roundtrip_latency_ms, 1)}
          sub={`Reported in ${fmtMs(t.reported_input_latency_ms, 1)} · out ${fmtMs(t.reported_output_latency_ms, 1)}`}
          icon={Gauge}
          tone="violet"
        />
        <Kpi
          label="Dropouts"
          value={running ? String(t.dropouts) : "—"}
          sub={`${t.xruns} XRUN · ${t.underruns} under · ${t.overruns} over`}
          icon={AlertTriangle}
          tone={t.dropouts > 0 ? "amber" : running ? "mint" : "slate"}
        />
        <Kpi
          label="Load"
          value={running ? `${t.dsp_load_percent.toFixed(1)}%` : "—"}
          sub={`Process CPU ${running ? t.cpu_load_percent.toFixed(1) + "%" : "—"}`}
          icon={Cpu}
          tone={t.dsp_load_percent > 70 ? "amber" : "mint"}
        />
      </div>

      <div className="grid grid-cols-12 gap-5">
        {/* Left column */}
        <div className="col-span-12 space-y-5 xl:col-span-8">
          {/* Meters */}
          <Panel className="p-5">
            <PanelHeader
              eyebrow="Live signal level"
              title="Channel Meters"
              icon={Waves}
              actions={
                <div className="flex items-center gap-2">
                  <Badge tone="mint">Peak</Badge>
                  <Badge tone="slate">RMS shaded</Badge>
                  <Badge tone="amber">Hold {uiPrefs.meterHoldMs >= 1000 ? `${uiPrefs.meterHoldMs / 1000}s` : `${uiPrefs.meterHoldMs}ms`}</Badge>
                </div>
              }
            />
            {!running ? (
              <div className="mt-4 rounded-xl border border-dashed border-line2/70 bg-[#080d15]/40 px-4 py-5 text-center text-[12px] leading-relaxed text-fog">
                The engine is not running. Start it to see live input levels after capture and output levels after routing and mixing. Meters are fed by lock-free per-channel peak/RMS accumulators from the audio callback.
              </div>
            ) : null}

            <div className="mt-4">
              <div className="mb-2.5 flex items-center gap-2">
                <span className="grid h-6 w-6 place-items-center rounded-md border border-[#1a5b49]/50 bg-[#0a2a22]/70 text-mint"><ArrowDownToLine size={12} /></span>
                <span className="eyebrow text-[10px] text-mist">Inputs · captured before routing</span>
                <span className="ml-auto text-[11px] text-fog">{t.input_meters.length} channel{t.input_meters.length === 1 ? "" : "s"}</span>
              </div>
              {t.input_meters.length === 0 ? (
                <div className="rounded-xl border border-dashed border-line2/70 px-4 py-4 text-center text-[11.5px] text-fog">No source channels in the active configuration. Enable an input or virtual input and apply.</div>
              ) : (
                <div className="grid gap-2.5" style={{ gridTemplateColumns: "repeat(auto-fill, 96px)" }}>
                  {t.input_meters.map((m, i) => (
                    <ChannelStrip key={m.id} meter={m} held={heldMeters.get(m.id) ?? 0} running={running} showDb={uiPrefs.showMeterDb} index={i} />
                  ))}
                </div>
              )}
            </div>

            <div className="mt-5 border-t border-line/60 pt-4">
              <div className="mb-2.5 flex items-center gap-2">
                <span className="grid h-6 w-6 place-items-center rounded-md border border-[#274b85]/60 bg-[#10203a]/70 text-azure2"><ArrowUpFromLine size={12} /></span>
                <span className="eyebrow text-[10px] text-mist">Outputs · after matrix mixing</span>
                <span className="ml-auto text-[11px] text-fog">{t.output_meters.length} channel{t.output_meters.length === 1 ? "" : "s"}</span>
              </div>
              {t.output_meters.length === 0 ? (
                <div className="rounded-xl border border-dashed border-line2/70 px-4 py-4 text-center text-[11.5px] text-fog">No destination channels in the active configuration. Enable an output or virtual output and apply.</div>
              ) : (
                <div className="grid gap-2.5" style={{ gridTemplateColumns: "repeat(auto-fill, 96px)" }}>
                  {t.output_meters.map((m, i) => (
                    <ChannelStrip key={m.id} meter={m} held={heldMeters.get(m.id) ?? 0} running={running} showDb={uiPrefs.showMeterDb} index={i} />
                  ))}
                </div>
              )}
            </div>
            <div className="mt-4 flex items-center justify-between text-[10.5px] text-fog/80">
              <span>Scale: dBFS. Meters map −60 dBFS … 0 dBFS across the full bar; values above are real per-block peak and RMS.</span>
              <button className="text-azure2 hover:underline" onClick={() => setPage("preferences")}>Meter preferences</button>
            </div>
          </Panel>

          {/* Load & timing */}
          <div className="grid grid-cols-1 gap-5 lg:grid-cols-2">
            <Panel className="p-5">
              <PanelHeader eyebrow="Processing" title="Load & Timing" icon={Cpu} actions={<Badge tone={rt.active ? "mint" : running ? "amber" : "slate"}>{rt.active ? "Real-time" : "Not RT"}</Badge>} />
              <div className="mt-4 space-y-4">
                <div>
                  <div className="flex items-end justify-between">
                    <div>
                      <div className="eyebrow text-[9px] text-fog/70">DSP load · routing &amp; resampling</div>
                      <div className="mono mt-1 text-[28px] font-semibold leading-none tracking-[-0.02em] text-snow">{running ? `${t.dsp_load_percent.toFixed(1)}%` : "—"}</div>
                    </div>
                    <div className="text-right text-[11px] text-fog">
                      <div>of one block period</div>
                      <div className="mt-0.5">{(t.estimated_block_ms ?? 0).toFixed(2)} ms budget</div>
                    </div>
                  </div>
                  <div className="mt-3">
                    <Sparkline values={history.dsp} color="#4f8dff" max={Math.max(10, ...history.dsp) * 1.2} height={50} />
                  </div>
                </div>
                <div>
                  <div className="flex items-end justify-between">
                    <div>
                      <div className="eyebrow text-[9px] text-fog/70">Process CPU · one core = 100%</div>
                      <div className="mono mt-1 text-[22px] font-semibold leading-none text-snow">{running ? `${t.cpu_load_percent.toFixed(1)}%` : "—"}</div>
                    </div>
                  </div>
                  <div className="mt-3">
                    <Sparkline values={history.cpu} color="#39d69a" max={Math.max(25, ...history.cpu) * 1.2} height={42} />
                  </div>
                </div>
                <div className="rounded-xl border border-line/70 bg-[#080d15]/55 p-3 text-[11.5px] leading-relaxed text-fog">
                  DSP load is measured inside the real-time routing callback only: it excludes device I/O waits and OS scheduling. CPU load covers the whole daemon process (including PipeWire/JACK helper threads and worker threads).
                </div>
              </div>
            </Panel>

            <Panel className="p-5">
              <PanelHeader eyebrow="Latency" title="Estimated vs Reported" icon={Activity} />
              <div className="mt-4 space-y-4">
                <LatencyBar label="Estimated · input" value={t.estimated_input_latency_ms} max={Math.max(10, t.estimated_roundtrip_latency_ms ?? 10)} tone="cyan" hint="period × periods + async ring target" />
                <LatencyBar label="Estimated · output" value={t.estimated_output_latency_ms} max={Math.max(10, t.estimated_roundtrip_latency_ms ?? 10)} tone="azure" hint="period × periods + async ring target" />
                <div className="h-px bg-line/70" />
                <LatencyBar label="Reported · input" value={running ? t.reported_input_latency_ms : null} max={Math.max(10, t.estimated_roundtrip_latency_ms ?? 10, t.reported_input_latency_ms ?? 0)} tone="mint" hint="ALSA delay / PipeWire pw_time / JACK port latency" actual />
                <LatencyBar label="Reported · output" value={running ? t.reported_output_latency_ms : null} max={Math.max(10, t.estimated_roundtrip_latency_ms ?? 10, t.reported_output_latency_ms ?? 0)} tone="mint" hint="ALSA delay / PipeWire pw_time / JACK port latency" actual />
                <div className="grid grid-cols-3 gap-2 pt-1">
                  <SmallFact label="Block" value={fmtMs(t.estimated_block_ms, 3)} />
                  <SmallFact label="Est. round trip" value={fmtMs(t.estimated_roundtrip_latency_ms, 2)} />
                  <SmallFact label="Hardware buffer" value={t.buffer_frames && t.sample_rate ? fmtMs(((t.buffer_frames * (t.periods ?? 2)) / t.sample_rate) * 1000, 2) : "—"} />
                </div>
                <p className="text-[11px] leading-relaxed text-fog/80">
                  Estimates are never presented as measurements. Reported latency is only displayed when the backend provides it; for PipeWire virtual sinks it can legitimately read close to zero.
                </p>
              </div>
            </Panel>
          </div>

          {/* Streams */}
          <Panel className="overflow-hidden">
            <div className="p-5 pb-3">
              <PanelHeader eyebrow="Backend streams" title="Stream & Ring Buffer Status" icon={Layers} />
            </div>
            {t.streams.length === 0 ? (
              <div className="px-5 pb-5 text-[12px] text-fog">No active streams. Start the engine to inspect each input/output path, its clock mode and ring buffer.</div>
            ) : (
              <div className="overflow-x-auto">
                <table className="w-full min-w-[760px] text-left">
                  <thead>
                    <tr className="border-y border-line/70 bg-[#080d15]/55 text-[10px] uppercase tracking-[0.1em] text-fog">
                      <th className="px-5 py-2.5 font-medium">Stream</th>
                      <th className="px-3 py-2.5 font-medium">Role</th>
                      <th className="px-3 py-2.5 font-medium">Clock path</th>
                      <th className="px-3 py-2.5 text-right font-medium">Drift</th>
                      <th className="px-3 py-2.5 font-medium">Ring fill</th>
                      <th className="px-5 py-2.5 text-right font-medium">XRUN / Under / Over</th>
                    </tr>
                  </thead>
                  <tbody>
                    {t.streams.map((s, i) => (
                      <tr key={i} className="border-b border-line/40 text-[12px] last:border-0">
                        <td className="px-5 py-3">
                          <div className="font-medium text-snow">{s.device_name}</div>
                          <div className="mono mt-0.5 text-[10px] text-fog">{s.channels} ch · {s.node_name ?? s.device_id}</div>
                        </td>
                        <td className="px-3 py-3">
                          <Badge tone={s.role === "input" ? "mint" : "azure"}>{s.role}</Badge>
                        </td>
                        <td className="px-3 py-3">
                          <div className="flex flex-wrap items-center gap-1.5">
                            {s.is_master ? <Badge tone="azure">Master callback</Badge> : <Badge tone="slate">Ring buffer</Badge>}
                            {s.resampled ? <Badge tone="cyan">Rubato resample</Badge> : s.is_master ? null : <Badge tone="slate">direct copy</Badge>}
                          </div>
                        </td>
                        <td className="mono px-3 py-3 text-right text-mist">{s.resampled ? fmtPpm(s.drift_ppm) : "—"}</td>
                        <td className="px-3 py-3">
                          {s.is_master ? (
                            <span className="mono text-[11px] text-fog">direct path</span>
                          ) : (
                            <div className="flex items-center gap-2">
                              <div className="w-[86px]"><LinearBar value={s.ring_fill_percent} max={100} tone={s.ring_fill_percent < 5 ? "amber" : "azure"} height={5} /></div>
                              <span className="mono text-[10.5px] text-fog">{s.ring_fill_percent.toFixed(0)}%</span>
                            </div>
                          )}
                        </td>
                        <td className="mono px-5 py-3 text-right text-[11.5px]">
                          <span className={s.xruns > 0 ? "text-rose" : "text-fog"}>{s.xruns}</span>
                          <span className="text-fog/40"> / </span>
                          <span className={s.underruns > 0 ? "text-amber" : "text-fog"}>{s.underruns}</span>
                          <span className="text-fog/40"> / </span>
                          <span className={s.overruns > 0 ? "text-amber" : "text-fog"}>{s.overruns}</span>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </Panel>

          {/* Event log */}
          <Panel className="overflow-hidden">
            <div className="flex flex-wrap items-center justify-between gap-3 p-5 pb-3">
              <PanelHeader eyebrow={`${xruns.length} recorded since daemon start`} title="XRUN & Event History" icon={History} />
              <div className="flex items-center gap-1.5">
                {(["all", "problems", "system"] as const).map((f) => (
                  <button
                    key={f}
                    onClick={() => setEventFilter(f)}
                    className={cls(
                      "rounded-lg border px-2.5 py-1 text-[11px] font-medium capitalize transition focus-ring",
                      eventFilter === f ? "border-[#3f66a8]/70 bg-[#14284b] text-snow" : "border-line/70 bg-panel/50 text-fog hover:text-mist",
                    )}
                  >
                    {f === "problems" ? "Dropouts" : f === "system" ? "System" : "All"}
                  </button>
                ))}
              </div>
            </div>
            <div className="max-h-[340px] overflow-y-auto">
              {recentEvents.length === 0 ? (
                <div className="mx-5 mb-5 flex items-center gap-3 rounded-xl border border-line/70 bg-[#080d15]/55 px-4 py-4">
                  <div className="grid h-9 w-9 place-items-center rounded-xl border border-[#1a5b49]/50 bg-[#0a2a22]/70 text-mint"><CheckCircle2 size={17} /></div>
                  <div>
                    <div className="text-[12.5px] font-medium text-snow">{xruns.length === 0 ? "No events recorded yet" : "No events match this filter"}</div>
                    <div className="mt-0.5 text-[11.5px] text-fog">XRUNs, ring-buffer underruns/overruns, device disconnects and recovery attempts are logged with millisecond timestamps and engine-relative time.</div>
                  </div>
                </div>
              ) : (
                <table className="w-full text-left">
                  <thead className="sticky top-0 z-10 bg-[#0a111c]">
                    <tr className="border-y border-line/70 text-[10px] uppercase tracking-[0.1em] text-fog">
                      <th className="px-5 py-2 font-medium">Time</th>
                      <th className="px-3 py-2 font-medium">Kind</th>
                      <th className="px-3 py-2 font-medium">Device</th>
                      <th className="px-3 py-2 font-medium">Message</th>
                      <th className="px-5 py-2 text-right font-medium">Engine time</th>
                    </tr>
                  </thead>
                  <tbody>
                    {recentEvents.map((e) => (
                      <tr key={e.seq} className="border-b border-line/35 text-[12px] last:border-0 hover:bg-panel3/25">
                        <td className="mono whitespace-nowrap px-5 py-2.5 text-[11px] text-fog">{new Date(e.timestamp).toLocaleTimeString()}</td>
                        <td className="px-3 py-2.5"><Badge tone={toneForXrun(e.kind)}>{xrunLabel(e.kind)}</Badge></td>
                        <td className="max-w-[150px] truncate px-3 py-2.5 text-mist">{e.device_name ?? "Engine"}</td>
                        <td className="px-3 py-2.5 text-mist">{e.message}</td>
                        <td className="mono whitespace-nowrap px-5 py-2.5 text-right text-[11px] text-fog">{e.engine_time_secs !== null ? `${e.engine_time_secs.toFixed(3)} s` : "—"}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              )}
            </div>
          </Panel>
        </div>

        {/* Right column */}
        <div className="col-span-12 space-y-5 xl:col-span-4">
          <Panel className="p-5">
            <PanelHeader eyebrow="Summary" title="Engine Status" actions={<StatusPill tone={toneForHealth[t.health]}>{healthLabel(t.health)}</StatusPill>} />
            <div className="mt-4 flex items-center gap-4">
              <ProgressRing value={healthScore} size={96} stroke={8} color={healthColor}>
                <div className="text-center">
                  <div className="mono text-[22px] font-semibold leading-none text-snow">{healthScore}</div>
                  <div className="eyebrow mt-1 text-[8px] text-fog/70">Health</div>
                </div>
              </ProgressRing>
              <div className="min-w-0 flex-1 space-y-1.5 text-[12px]">
                <FactRow label="Engine" value={engineStatusLabel(t.status)} />
                <FactRow label="Backend" value={backendLabel(t.backend)} />
                <FactRow label="Sample rate" value={t.sample_rate ? fmtRate(t.sample_rate) : "—"} />
                <FactRow label="Buffer" value={t.buffer_frames ? `${t.buffer_frames} frames × ${t.periods}` : "—"} />
                <FactRow label="Input channels" value={t.input_channels ? `${t.input_channels}` : "0"} />
                <FactRow label="Output channels" value={t.output_channels ? `${t.output_channels}` : "0"} />
                <FactRow label="Active routes" value={`${t.active_routes} of ${Math.max(t.total_sources * t.total_destinations, 0)} possible`} />
              </div>
            </div>
            {t.last_error ? (
              <InfoBanner tone="rose" icon={AlertTriangle} className="mt-4" title="Last engine error">
                {t.last_error}
              </InfoBanner>
            ) : null}
          </Panel>

          <Panel className="p-5">
            <PanelHeader
              eyebrow="Scheduling"
              title="Real-Time Status"
              icon={Zap}
              actions={<Badge tone={rt.active ? "mint" : running ? "amber" : "slate"}>{rt.active ? "Active" : "Inactive"}</Badge>}
            />
            <div className="mt-4 space-y-2">
              <FactRow label="Policy" value={rt.policy} />
              <FactRow label="Priority" value={rt.priority > 0 ? String(rt.priority) : "—"} />
              <FactRow label="Method" value={rt.method} />
              <FactRow label="RTKit available" value={rt.rtkit_available ? "Yes" : "No"} />
            </div>
            {rt.note ? <p className="mt-3 rounded-xl border border-line/70 bg-[#080d15]/55 p-3 text-[11.5px] leading-relaxed text-fog">{rt.note}</p> : null}
            {!rt.active && running ? (
              <div className="mt-3 flex items-start gap-2 rounded-xl border border-[#6b4b1b]/50 bg-[#2c200d]/50 p-3 text-[11.5px] leading-relaxed text-[#ffd08a]">
                <TriangleAlert size={14} className="mt-0.5 shrink-0" />
                <span>Without real-time priority, the audio callback competes with normal processes. Small buffers may still work on an idle system, but are prone to dropouts under load.</span>
              </div>
            ) : null}
          </Panel>

          <Panel className="p-5">
            <PanelHeader
              eyebrow="Clocking"
              title="Aggregation & Clock Sync"
              icon={Layers}
              actions={<Badge tone={!running ? "slate" : clockCritical ? "rose" : "mint"}>{!running ? "Standby" : clockCritical ? "Not locked" : "Synchronised"}</Badge>}
            />
            <div className="mt-3 text-[12px] leading-relaxed text-mist">{t.aggregation.mode ? aggregationLabel(t.aggregation.mode) : "Single device"}</div>
            <div className="mt-3 space-y-2">
              {t.clocks.length === 0 ? (
                <div className="rounded-xl border border-dashed border-line2/70 px-3.5 py-4 text-center text-[11.5px] leading-relaxed text-fog">
                  Clock mode, drift and ring fill are reported for every stream once the engine is running.
                </div>
              ) : (
                t.clocks.map((c, i) => <ClockRow key={`${c.device_id}-${c.role}-${i}`} c={c} running={running} />)
              )}
            </div>
            {t.aggregation.notes.length > 0 ? (
              <div className="mt-3 space-y-1.5">
                {t.aggregation.notes.map((n, i) => (
                  <div key={i} className={cls("flex items-start gap-2 rounded-lg border px-2.5 py-2 text-[11px] leading-relaxed", i === t.aggregation.notes.length - 1 && (clockCritical || /not reliable|exceed/i.test(n)) ? "border-[#74283a]/55 bg-[#2e1019]/55 text-[#ffc0cd]" : "border-line/60 bg-[#080d15]/45 text-fog")}>
                    {clockCritical && i === t.aggregation.notes.length - 1 ? <AlertTriangle size={12} className="mt-0.5 shrink-0" /> : <Info size={12} className="mt-0.5 shrink-0" />}
                    <span>{n}</span>
                  </div>
                ))}
              </div>
            ) : null}
          </Panel>

          <Panel className="p-5">
            <PanelHeader eyebrow="Help" title="Reading the numbers" icon={Info} />
            <ul className="mt-3 space-y-2 text-[11.5px] leading-relaxed text-fog">
              <li>• <span className="text-mist">XRUN</span> is a hardware buffer over/underflow reported by the backend. <span className="text-mist">Underrun</span> and <span className="text-mist">Overrun</span> count asynchronous ring misses.</li>
              <li>• <span className="text-mist">DSP load</span> should stay well below 70% at your chosen period, leaving scheduling headroom for other applications.</li>
              <li>• <span className="text-mist">Drift</span> is measured by the adaptive resampler loop. A stable reading near your hardware's real crystal difference means drift compensation is working.</li>
              <li>• A single dropout during startup or device reconfiguration is common; repeated dropouts under normal playback require attention.</li>
            </ul>
          </Panel>
        </div>
      </div>
    </div>
  );
}

function LatencyBar({ label, value, max, tone, hint, actual }: { label: string; value: number | null; max: number; tone: Tone; hint: string; actual?: boolean }) {
  return (
    <div>
      <div className="flex items-center justify-between text-[12px]">
        <span className="flex items-center gap-1.5 text-mist">
          {label}
          {actual ? <span className="rounded border border-line/70 px-1.5 py-px text-[9px] uppercase tracking-[0.08em] text-fog/70">reported</span> : null}
        </span>
        <span className="mono text-[13px] font-medium text-snow">{fmtMs(value, 2)}</span>
      </div>
      <div className="mt-1.5"><LinearBar value={value ?? 0} max={max} tone={tone} /></div>
      <div className="mt-1 text-[10px] text-fog/65">{hint}</div>
    </div>
  );
}

function SmallFact({ label, value }: { label: string; value: string }) {
  return (
    <div className="rounded-lg border border-line/60 bg-[#080d15]/55 px-2.5 py-2">
      <div className="eyebrow text-[8.5px] text-fog/65">{label}</div>
      <div className="mono mt-1 text-[12px] font-medium text-mist">{value}</div>
    </div>
  );
}

function FactRow({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex items-center justify-between gap-3 text-[11.5px]">
      <span className="text-fog">{label}</span>
      <span className="mono truncate text-right text-mist">{value}</span>
    </div>
  );
}

function ClockRow({ c, running }: { c: ClockStatus; running: boolean }) {
  const critical = c.mode === "async_resampled" && !c.locked;
  return (
    <div className={cls("rounded-xl border px-3 py-2.5", critical ? "border-[#74283a]/60 bg-[#2e1019]/45" : c.locked || !running ? "border-line/70 bg-[#080d15]/55" : "border-[#6b4b1b]/50 bg-[#2c200d]/40")}>
      <div className="flex items-center gap-2.5">
        <span className={cls("grid h-7 w-7 shrink-0 place-items-center rounded-lg border", critical ? "border-[#74283a]/60 bg-[#3b1521]/70 text-rose" : c.locked || !running ? "border-[#1a5b49]/50 bg-[#0a2a22]/70 text-mint" : "border-[#6b4b1b]/50 bg-[#2c200d]/70 text-amber")}>
          {critical ? <LockOpen size={13} /> : <Lock size={13} />}
        </span>
        <div className="min-w-0 flex-1">
          <div className="truncate text-[12px] font-medium text-snow">{c.device_name}</div>
          <div className="mt-0.5 text-[10.5px] text-fog">{c.role === "input" ? "Input" : "Output"} · {clockModeLabel(c.mode)}</div>
        </div>
        <div className="text-right">
          <div className={cls("mono text-[11.5px]", critical ? "text-rose" : "text-mist")}>{c.mode === "async_resampled" ? fmtPpm(c.drift_ppm) : c.mode === "master" ? "0 ppm" : "—"}</div>
          <div className="mono mt-0.5 text-[10px] text-fog">{c.ring_fill_percent !== null ? `fill ${c.ring_fill_percent.toFixed(0)}%` : "direct"}</div>
        </div>
      </div>
      {c.note ? <div className={cls("mt-2 text-[10.5px] leading-relaxed", critical ? "text-[#ffb3c2]" : "text-fog/80")}>{c.note}</div> : null}
    </div>
  );
}
