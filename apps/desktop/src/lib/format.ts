import type { Backend, DeviceKind, DeviceStatus, EngineStatus, HealthStatus, XrunKind } from "./types";

export function cls(...parts: (string | false | null | undefined)[]): string {
  return parts.filter(Boolean).join(" ");
}

export function fmtRate(hz: number): string {
  if (hz % 1000 === 0) return `${(hz / 1000).toFixed(hz % 10000 === 0 ? 0 : 1)} kHz`;
  return `${(hz / 1000).toFixed(1)} kHz`;
}

export function fmtHz(hz: number): string {
  return `${hz.toLocaleString("en-US")} Hz`;
}

export function fmtMs(ms: number | null | undefined, digits = 2): string {
  if (ms === null || ms === undefined || !Number.isFinite(ms)) return "—";
  if (ms >= 100) return `${ms.toFixed(0)} ms`;
  return `${ms.toFixed(digits)} ms`;
}

export function fmtDb(db: number): string {
  const sign = db > 0 ? "+" : "";
  return `${sign}${db.toFixed(1)} dB`;
}

export function fmtPpm(ppm: number): string {
  const sign = ppm > 0 ? "+" : "";
  return `${sign}${ppm.toFixed(1)} ppm`;
}

export function linearToDb(v: number): number {
  if (v <= 1e-6) return -120;
  return 20 * Math.log10(v);
}

export function fmtUptime(secs: number): string {
  if (!Number.isFinite(secs) || secs <= 0) return "0s";
  const s = Math.floor(secs);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const r = s % 60;
  if (h > 0) return `${h}h ${m}m ${String(r).padStart(2, "0")}s`;
  if (m > 0) return `${m}m ${String(r).padStart(2, "0")}s`;
  return `${r}s`;
}

export function fmtDate(iso: string | null | undefined): string {
  if (!iso) return "—";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return d.toLocaleString(undefined, { year: "numeric", month: "short", day: "2-digit", hour: "2-digit", minute: "2-digit" });
}

export function fmtTime(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return d.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit", second: "2-digit" });
}

export function backendLabel(b: Backend | string | null | undefined): string {
  switch (b) {
    case "pipewire":
      return "PipeWire";
    case "alsa":
      return "ALSA Direct";
    case "jack":
      return "JACK";
    default:
      return "—";
  }
}

export function backendShort(b: Backend | string | null | undefined): string {
  switch (b) {
    case "pipewire":
      return "PipeWire";
    case "alsa":
      return "ALSA";
    case "jack":
      return "JACK";
    default:
      return "—";
  }
}

export function kindLabel(k: DeviceKind): string {
  switch (k) {
    case "usb":
      return "USB audio";
    case "onboard":
      return "Onboard";
    case "hdmi":
      return "HDMI";
    case "bluetooth":
      return "Bluetooth";
    case "professional":
      return "Pro interface";
    case "virtual":
      return "Virtual";
    default:
      return "Audio device";
  }
}

export function statusLabel(s: DeviceStatus): string {
  switch (s) {
    case "available":
      return "Available";
    case "busy":
      return "In use";
    case "unavailable":
      return "Unavailable";
    default:
      return "Disconnected";
  }
}

export function engineStatusLabel(s: EngineStatus): string {
  switch (s) {
    case "running":
      return "Engine Online";
    case "stopped":
      return "Engine Offline";
    case "starting":
      return "Starting…";
    case "stopping":
      return "Stopping…";
    case "error":
      return "Engine Error";
  }
}

export function healthLabel(h: HealthStatus): string {
  switch (h) {
    case "healthy":
      return "Healthy";
    case "degraded":
      return "Degraded";
    case "critical":
      return "Critical";
    default:
      return "Idle";
  }
}

export function xrunLabel(k: XrunKind): string {
  switch (k) {
    case "xrun":
      return "XRUN";
    case "underrun":
      return "Underrun";
    case "overrun":
      return "Overrun";
    case "dropout":
      return "Dropout";
    case "disconnect":
      return "Disconnect";
    case "recovery":
      return "Recovery";
    case "startup":
      return "Startup";
    case "engine":
      return "Engine";
    case "clock":
      return "Clock";
  }
}

export function clockModeLabel(mode: string): string {
  switch (mode) {
    case "master":
      return "Master clock";
    case "async_resampled":
      return "Async · resampled";
    case "shared_clock":
      return "Shared clock";
    case "pipewire_graph":
    case "pipe_wire_graph":
      return "PipeWire graph";
    case "jack_graph":
      return "JACK graph";
    default:
      return mode;
  }
}

export function aggregationLabel(mode: string): string {
  switch (mode) {
    case "single":
      return "Single device";
    case "shared_clock":
      return "Shared hardware clock";
    case "pipewire_graph":
    case "pipe_wire_graph":
      return "PipeWire graph clock";
    case "jack_graph":
      return "JACK graph clock";
    case "async_resampled":
      return "Asynchronous · adaptive resampling";
    case "timer":
      return "Virtual clock (timer master)";
    default:
      return mode;
  }
}

export function configsEqual(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

export function clamp(v: number, lo: number, hi: number): number {
  return Math.min(hi, Math.max(lo, v));
}

export function errorMessage(e: unknown): string {
  if (typeof e === "string") return e;
  if (e && typeof e === "object") {
    const o = e as { message?: unknown; code?: unknown };
    if (typeof o.message === "string") return o.message;
    try {
      return JSON.stringify(e);
    } catch {
      return "Unknown error";
    }
  }
  return String(e);
}

export function errorCode(e: unknown): string | null {
  if (e && typeof e === "object" && "code" in e && typeof (e as { code?: unknown }).code === "string") {
    return (e as { code: string }).code;
  }
  return null;
}

export function errorData(e: unknown): Record<string, unknown> | null {
  if (e && typeof e === "object" && "data" in e) {
    const d = (e as { data?: unknown }).data;
    if (d && typeof d === "object") return d as Record<string, unknown>;
  }
  return null;
}

/** Convert a buffer mode label e.g. "S32_LE" to a friendly chip label. */
export function formatLabel(f: string): string {
  return f.replace("_LE", " LE").replace("F32", "Float32").replace("S32", "Int32").replace("S16", "Int16");
}

export const STANDARD_RATES = [44100, 48000, 88200, 96000, 176400, 192000];
export const STANDARD_BUFFERS = [16, 32, 64, 128, 256, 512, 1024, 2048];
export const STANDARD_PERIODS = [2, 3, 4];

export function toneForXrun(kind: XrunKind): "slate" | "azure" | "mint" | "amber" | "rose" | "violet" | "cyan" {
  switch (kind) {
    case "xrun":
      return "rose";
    case "underrun":
    case "overrun":
    case "dropout":
      return "amber";
    case "disconnect":
      return "rose";
    case "recovery":
      return "mint";
    case "startup":
    case "clock":
      return "cyan";
    case "engine":
      return "violet";
    default:
      return "slate";
  }
}
