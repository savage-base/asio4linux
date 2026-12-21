import { Cpu, Lock, Power, Unlock } from "lucide-react";
import { backendShort, cls, engineStatusLabel, fmtRate } from "../lib/format";
import { useApp, type PageId } from "../lib/store";
import { Button, StatusPill, toneForStatus } from "./ui";

export const PAGE_META: Record<PageId, { title: string; subtitle: string }> = {
  dashboard: { title: "Dashboard", subtitle: "Your audio engine at a glance" },
  devices: { title: "Audio Devices", subtitle: "Hardware discovery, capabilities and device selection" },
  engine: { title: "Engine Settings", subtitle: "Low-latency configuration, clocking and real-time behaviour" },
  routing: { title: "Routing Matrix", subtitle: "Connect sources to destinations with per-route gain" },
  virtual: { title: "Virtual Devices", subtitle: "PipeWire virtual inputs and outputs for applications" },
  profiles: { title: "Profiles", subtitle: "Complete engine configurations you can apply, export and share" },
  performance: { title: "Performance Monitor", subtitle: "Live engine health, meters, clock sync and XRUN history" },
  diagnostics: { title: "System Diagnostics", subtitle: "Host overview, optimisation audit and exportable reports" },
  preferences: { title: "Preferences", subtitle: "Daemon behaviour, interface options and file locations" },
};

export function Topbar() {
  const { page, telemetry, config, toggleEngine, busy, connected } = useApp();
  const meta = PAGE_META[page];
  const running = telemetry.status === "running";
  const active = running || telemetry.status === "starting";
  const backend = telemetry.backend ?? config.backend;
  const rate = telemetry.sample_rate ?? config.sample_rate;
  const buffer = telemetry.buffer_frames ?? config.buffer_frames;
  const rt = telemetry.realtime;

  return (
    <header className="relative z-10 flex h-[70px] shrink-0 items-center justify-between gap-6 border-b border-white/[0.06] bg-[#070b12]/70 px-7 backdrop-blur-xl">
      <div className="min-w-0">
        <h1 className="truncate text-[19px] font-semibold tracking-[-0.02em] text-snow">{meta.title}</h1>
        <p className="mt-0.5 truncate text-[12px] text-fog">{meta.subtitle}</p>
      </div>

      <div className="flex shrink-0 items-center gap-2.5">
        {connected ? (
          <>
            <div className="hidden items-center gap-2 xl:flex">
              <span className="rounded-lg border border-line/80 bg-panel/70 px-2.5 py-1.5 text-[11px] text-mist">
                <span className="text-fog">Backend </span>
                <span className="font-medium text-snow">{backendShort(backend)}</span>
              </span>
              <span className="mono rounded-lg border border-line/80 bg-panel/70 px-2.5 py-1.5 text-[11px] text-mist">
                {fmtRate(rate)} <span className="text-fog/50">·</span> {buffer} frames
              </span>
              <span
                className={cls(
                  "inline-flex items-center gap-1.5 rounded-lg border px-2.5 py-1.5 text-[11px] font-medium",
                  rt.active ? "border-[#1a5b49]/60 bg-[#0b2a22]/70 text-[#7af0c2]" : "border-line/80 bg-panel/70 text-fog",
                )}
                title={rt.note ?? (rt.active ? "Real-time scheduling active" : "Real-time scheduling inactive")}
              >
                {rt.active ? <Lock size={11} /> : <Unlock size={11} />}
                {rt.active ? `RT ${rt.priority > 0 ? rt.priority : ""}` : "No RT"}
              </span>
            </div>
            <StatusPill tone={toneForStatus[telemetry.status]} pulse={running}>
              {engineStatusLabel(telemetry.status)}
            </StatusPill>
            <Button
              size="sm"
              variant={active ? "secondary" : "primary"}
              icon={active ? undefined : Power}
              loading={busy !== null && (busy.startsWith("Starting") || busy.startsWith("Stopping"))}
              disabled={!!busy}
              onClick={() => void toggleEngine()}
              className="ml-1"
            >
              {active ? "Stop" : "Start"}
            </Button>
          </>
        ) : (
          <span className="inline-flex items-center gap-2 rounded-lg border border-[#74283a]/60 bg-[#2e1019]/70 px-2.5 py-1.5 text-[11px] text-[#ff9aaf]">
            <Cpu size={12} /> Engine daemon offline
          </span>
        )}
      </div>
    </header>
  );
}
