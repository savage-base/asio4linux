import {
  Activity,
  AudioLines,
  Bookmark,
  Cable,
  LayoutDashboard,
  Settings,
  SlidersHorizontal,
  Stethoscope,
  Waypoints,
  type LucideIcon,
} from "lucide-react";
import { backendShort, cls, engineStatusLabel, fmtMs } from "../lib/format";
import { useApp, type PageId } from "../lib/store";

const NAV: { section: string; items: { id: PageId; label: string; icon: LucideIcon }[] }[] = [
  {
    section: "Control",
    items: [
      { id: "dashboard", label: "Dashboard", icon: LayoutDashboard },
      { id: "devices", label: "Audio Devices", icon: AudioLines },
      { id: "engine", label: "Engine Settings", icon: SlidersHorizontal },
      { id: "routing", label: "Routing Matrix", icon: Waypoints },
      { id: "virtual", label: "Virtual Devices", icon: Cable },
      { id: "profiles", label: "Profiles", icon: Bookmark },
    ],
  },
  {
    section: "Insight",
    items: [
      { id: "performance", label: "Performance Monitor", icon: Activity },
      { id: "diagnostics", label: "System Diagnostics", icon: Stethoscope },
      { id: "preferences", label: "Preferences", icon: Settings },
    ],
  },
];

export function BrandMark({ size = 36 }: { size?: number }) {
  return (
    <div
      className="relative grid shrink-0 place-items-center overflow-hidden rounded-[11px] border border-[#6ea3ff]/40 bg-gradient-to-br from-[#5f9bff] via-[#2f67e0] to-[#132c70] shadow-[0_0_26px_-6px_rgba(79,141,255,0.85),inset_0_1px_0_rgba(255,255,255,0.35)]"
      style={{ width: size, height: size }}
    >
      <svg width={size * 0.66} height={size * 0.66} viewBox="0 0 24 24" fill="none" aria-hidden>
        <path d="M4 14.5h2.2l1.6-7 2.4 11 2.5-14 2.4 10 1.6-5H20" stroke="white" strokeWidth="2.1" strokeLinecap="round" strokeLinejoin="round" />
      </svg>
      <div className="pointer-events-none absolute inset-x-0 top-0 h-1/2 bg-gradient-to-b from-white/20 to-transparent" />
    </div>
  );
}

export function Sidebar() {
  const { page, setPage, telemetry, config } = useApp();
  const running = telemetry.status === "running";
  const statusColor =
    telemetry.status === "running"
      ? "text-mint"
      : telemetry.status === "error"
        ? "text-rose"
        : telemetry.status === "starting" || telemetry.status === "stopping"
          ? "text-amber"
          : "text-fog";
  const latency = telemetry.estimated_roundtrip_latency_ms;

  return (
    <aside className="relative z-20 flex h-full w-[244px] shrink-0 flex-col border-r border-white/[0.06] bg-[#070b12]/90 backdrop-blur-xl">
      <div className="flex items-center gap-3 px-5 pb-5 pt-6">
        <BrandMark size={38} />
        <div className="min-w-0">
          <div className="text-[15px] font-bold tracking-[0.06em] text-snow">ASIO4LINUX</div>
          <div className="eyebrow mt-0.5 text-[9px] tracking-[0.2em] text-fog/80">Pro Audio Engine</div>
        </div>
      </div>

      <nav className="min-h-0 flex-1 overflow-y-auto px-3 pb-4">
        {NAV.map((group) => (
          <div key={group.section} className="mb-5">
            <div className="eyebrow mb-2 px-3 text-[9.5px] text-fog/70">{group.section}</div>
            <div className="space-y-1">
              {group.items.map((item) => {
                const active = page === item.id;
                const Icon = item.icon;
                return (
                  <button
                    key={item.id}
                    onClick={() => setPage(item.id)}
                    className={cls(
                      "group relative flex w-full items-center gap-3 rounded-[11px] px-3 py-[9px] text-left text-[13px] font-medium transition-all duration-150 focus-ring",
                      active
                        ? "bg-gradient-to-r from-[#1a2e55] to-[#101a2e]/60 text-snow shadow-[inset_0_1px_0_rgba(255,255,255,0.05)]"
                        : "text-fog hover:bg-panel3/50 hover:text-mist",
                    )}
                  >
                    {active ? (
                      <span className="absolute left-0 top-1/2 h-5 w-[3px] -translate-y-1/2 rounded-r-full bg-azure shadow-[0_0_12px_2px_rgba(79,141,255,0.7)]" />
                    ) : null}
                    <Icon size={16} strokeWidth={2} className={cls("shrink-0 transition-colors", active ? "text-azure2" : "text-fog/80 group-hover:text-mist")} />
                    <span className="truncate">{item.label}</span>
                    {item.id === "performance" && running ? (
                      <span className="ml-auto flex items-center gap-1.5">
                        <span className="live-dot text-mint" />
                      </span>
                    ) : null}
                  </button>
                );
              })}
            </div>
          </div>
        ))}
      </nav>

      <div className="px-3 pb-4">
        <button
          onClick={() => setPage("dashboard")}
          className="group panel-flat block w-full px-3.5 py-3 text-left transition hover:border-[#34496c] focus-ring"
        >
          <div className="flex items-center justify-between">
            <span className={cls("flex items-center gap-2 text-[11.5px] font-semibold", statusColor)}>
              {running ? <span className="live-dot" /> : <span className="h-[7px] w-[7px] rounded-full bg-current opacity-70" />}
              {engineStatusLabel(telemetry.status)}
            </span>
            <span className="mono text-[10px] text-fog/70">{backendShort(telemetry.backend ?? config.backend)}</span>
          </div>
          <div className="mt-2.5 flex items-end justify-between gap-2">
            <div>
              <div className="eyebrow text-[9px] text-fog/60">Round trip est.</div>
              <div className="mono mt-0.5 text-[16px] font-semibold leading-none text-snow">{fmtMs(latency, 1)}</div>
            </div>
            <div className="text-right">
              <div className="eyebrow text-[9px] text-fog/60">Period</div>
              <div className="mono mt-0.5 text-[11.5px] leading-none text-mist">
                {config.buffer_frames} <span className="text-fog/70">@</span> {config.sample_rate / 1000}k
              </div>
            </div>
          </div>
        </button>
        <div className="mt-3 flex items-center justify-between px-1.5 text-[10px] text-fog/45">
          <span className="mono">v{__APP_VERSION__}</span>
          <span>Native Linux audio</span>
        </div>
      </div>
    </aside>
  );
}
