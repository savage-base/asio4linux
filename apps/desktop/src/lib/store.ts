import { create } from "zustand";
import { rpc, subscribeEngine, type BridgeState, type EngineEvent } from "./bridge";
import { configsEqual, errorCode, errorData, errorMessage } from "./format";
import type {
  DeviceList,
  EngineConfig,
  EngineTelemetry,
  Preferences,
  Profile,
  SystemOverview,
  ValidationReport,
  XrunEvent,
} from "./types";

export type PageId =
  | "dashboard"
  | "devices"
  | "engine"
  | "routing"
  | "virtual"
  | "profiles"
  | "performance"
  | "diagnostics"
  | "preferences";

export type ToastLevel = "success" | "info" | "warning" | "error";
export interface Toast {
  id: number;
  level: ToastLevel;
  message: string;
}

export const emptyConfig: EngineConfig = {
  backend: "pipewire",
  input_devices: [],
  output_devices: [],
  sample_rate: 48000,
  buffer_frames: 256,
  periods: 2,
  channel_names: {},
  routing: { connections: [] },
  virtual_devices: [],
  sync: {
    allow_async_aggregation: true,
    drift_compensation: true,
    max_drift_ppm: 1000,
    target_fill_percent: 50,
    resampler_quality: "balanced",
  },
  pipewire: { manage_clock: true },
  realtime: { request_rtkit: true, priority: 75 },
};

export const emptyTelemetry: EngineTelemetry = {
  status: "stopped",
  health: "idle",
  backend: null,
  active_input_devices: [],
  active_output_devices: [],
  input_channels: 0,
  output_channels: 0,
  total_sources: 0,
  total_destinations: 0,
  active_routes: 0,
  sample_rate: null,
  buffer_frames: null,
  periods: null,
  estimated_block_ms: null,
  estimated_input_latency_ms: null,
  estimated_output_latency_ms: null,
  estimated_roundtrip_latency_ms: null,
  reported_input_latency_ms: null,
  reported_output_latency_ms: null,
  xruns: 0,
  underruns: 0,
  overruns: 0,
  dropouts: 0,
  dsp_load_percent: 0,
  cpu_load_percent: 0,
  realtime: { rtkit_available: false, active: false, priority: 0, policy: "SCHED_OTHER", method: "none", note: null },
  clocks: [],
  aggregation: { mode: "single", locked: false, notes: [] },
  input_meters: [],
  output_meters: [],
  streams: [],
  last_error: null,
  warnings: [],
  started_at: null,
  uptime_secs: 0,
  recovering: false,
  recovery_attempt: 0,
  backend_detail: null,
};

export const emptyDevices: DeviceList = {
  devices: [],
  backends: [],
  refreshed_at: "",
  pipewire_clock: null,
  default_sink: null,
  default_source: null,
};

export const defaultPreferences: Preferences = {
  auto_start_engine: false,
  auto_recover: true,
  telemetry_interval_ms: 50,
  confirm_restart: true,
  xrun_history_limit: 300,
};

const deep = <T,>(v: T): T => JSON.parse(JSON.stringify(v)) as T;

interface AppState {
  page: PageId;
  setPage: (p: PageId) => void;

  booting: boolean;
  connected: boolean;
  bootError: string | null;
  bridgeError: string | null;
  busy: string | null;

  telemetry: EngineTelemetry;
  devices: DeviceList;
  config: EngineConfig;
  draft: EngineConfig;
  draftValidation: ValidationReport | null;
  profiles: Profile[];
  preferences: Preferences;
  overview: SystemOverview | null;
  xruns: XrunEvent[];
  toasts: Toast[];

  boot: () => Promise<void>;
  loadAll: () => Promise<void>;
  refreshDevices: () => Promise<void>;
  reloadProfiles: () => Promise<void>;
  reloadXruns: () => Promise<void>;
  reloadOverview: () => Promise<void>;

  setDraft: (updater: (draft: EngineConfig) => EngineConfig) => void;
  discardDraft: () => void;
  validateDraft: () => Promise<void>;
  applyDraft: (startAfter?: boolean) => Promise<boolean>;
  setAppliedConfig: (config: EngineConfig, telemetry: EngineTelemetry) => void;
  startEngine: () => Promise<void>;
  stopEngine: () => Promise<void>;
  toggleEngine: () => Promise<void>;

  addToast: (level: ToastLevel, message: string) => void;
  removeToast: (id: number) => void;

  handleEvent: (evt: EngineEvent) => void;
  handleBridge: (state: BridgeState) => void;
}

let listenerSetup: Promise<void> | null = null;
let validationSeq = 0;
let validationTimer: number | undefined;
let toastSeq = 0;

function scheduleValidation(get: () => AppState) {
  if (validationTimer) window.clearTimeout(validationTimer);
  validationTimer = window.setTimeout(() => {
    void get().validateDraft();
  }, 260);
}

export const useApp = create<AppState>((set, get) => ({
  page: "dashboard",
  setPage: (p) => set({ page: p }),

  booting: true,
  connected: false,
  bootError: null,
  bridgeError: null,
  busy: null,

  telemetry: emptyTelemetry,
  devices: emptyDevices,
  config: emptyConfig,
  draft: emptyConfig,
  draftValidation: null,
  profiles: [],
  preferences: defaultPreferences,
  overview: null,
  xruns: [],
  toasts: [],

  boot: async () => {
    if (get().booting && get().connected) return;
    set({ booting: true, bootError: null });
    try {
      if (!listenerSetup) {
        listenerSetup = subscribeEngine(
          (evt) => get().handleEvent(evt),
          (state) => get().handleBridge(state),
        ).then(() => undefined);
      }
      await listenerSetup;
      await get().loadAll();
      set({ booting: false, connected: true, bootError: null });
      void get().validateDraft();
    } catch (e) {
      set({ booting: false, connected: false, bootError: errorMessage(e) });
    }
  },

  loadAll: async () => {
    const [telemetry, devices, config, profiles, preferences, xruns, overview] = await Promise.all([
      rpc<EngineTelemetry>("engine.status"),
      rpc<DeviceList>("devices.list"),
      rpc<EngineConfig>("config.get"),
      rpc<Profile[]>("profiles.list"),
      rpc<Preferences>("preferences.get"),
      rpc<XrunEvent[]>("engine.xruns"),
      rpc<SystemOverview>("system.overview"),
    ]);
    const cfg = config ?? emptyConfig;
    set((s) => {
      const keepDraft = !configsEqual(s.draft, s.config) && s.overview !== null;
      return {
        telemetry,
        devices,
        config: cfg,
        draft: keepDraft ? s.draft : deep(cfg),
        profiles,
        preferences,
        xruns: [...xruns].sort((a, b) => a.seq - b.seq),
        overview,
        connected: true,
        bootError: null,
      };
    });
  },

  refreshDevices: async () => {
    set({ busy: "Refreshing devices…" });
    try {
      const devices = await rpc<DeviceList>("devices.refresh");
      const dirty = !configsEqual(get().draft, get().config);
      set((s) => ({ devices, draft: dirty ? s.draft : deep(s.config) }));
      scheduleValidation(get);
    } catch (e) {
      get().addToast("error", errorMessage(e));
    } finally {
      set({ busy: null });
    }
  },

  reloadProfiles: async () => {
    try {
      const profiles = await rpc<Profile[]>("profiles.list");
      set({ profiles });
    } catch (e) {
      get().addToast("error", errorMessage(e));
    }
  },

  reloadXruns: async () => {
    try {
      const xruns = await rpc<XrunEvent[]>("engine.xruns");
      set({ xruns: [...xruns].sort((a, b) => a.seq - b.seq) });
    } catch {
      /* non-critical */
    }
  },

  reloadOverview: async () => {
    try {
      const overview = await rpc<SystemOverview>("system.overview");
      set({ overview });
    } catch {
      /* non-critical */
    }
  },

  setDraft: (updater) => {
    const current = get().draft;
    const next = updater(deep(current));
    set({ draft: next });
    scheduleValidation(get);
  },

  discardDraft: () => {
    set((s) => ({ draft: deep(s.config) }));
    scheduleValidation(get);
  },

  validateDraft: async () => {
    const cfg = get().draft;
    const seq = ++validationSeq;
    try {
      const report = await rpc<ValidationReport>("profiles.validate", { config: cfg });
      if (seq === validationSeq && get().draft === cfg) {
        set({ draftValidation: report });
      }
    } catch {
      /* validation is refreshed again on the next change */
    }
  },

  applyDraft: async (startAfter = false) => {
    if (get().busy) return false;
    const draft = deep(get().draft);
    set({ busy: "Applying configuration…" });
    let ok = false;
    try {
      const res = await rpc<{ telemetry: EngineTelemetry; config: EngineConfig; restarted: boolean }>(
        "engine.configure",
        { config: draft },
      );
      set({
        config: deep(res.config),
        draft: deep(res.config),
        telemetry: res.telemetry,
      });
      get().addToast(
        "success",
        res.restarted ? "Configuration applied — engine restarted with the new settings." : "Configuration saved.",
      );
      ok = true;
      if (startAfter && res.telemetry.status !== "running") {
        await rpc<EngineTelemetry>("engine.start");
        const telemetry = await rpc<EngineTelemetry>("engine.status");
        set({ telemetry });
      }
    } catch (e) {
      if (errorCode(e) === "validation_failed") {
        const data = errorData(e);
        const report = data?.report as ValidationReport | undefined;
        if (report) {
          set({ draftValidation: report });
          const first = report.issues.find((i) => i.severity === "error");
          get().addToast("error", first ? first.message : "The configuration is not valid.");
        } else {
          get().addToast("error", errorMessage(e));
        }
      } else {
        get().addToast("error", errorMessage(e));
        // The daemon may have persisted the configuration and stopped the
        // engine after a backend failure; resynchronise with reality.
        try {
          const [cfg, tel] = await Promise.all([
            rpc<EngineConfig>("config.get"),
            rpc<EngineTelemetry>("engine.status"),
          ]);
          set({ config: cfg, telemetry: tel });
        } catch {
          /* ignore */
        }
      }
      ok = false;
    } finally {
      set({ busy: null });
    }
    void get().validateDraft();
    return ok;
  },

  setAppliedConfig: (config, telemetry) => {
    set({ config: deep(config), draft: deep(config), telemetry });
    void get().validateDraft();
  },

  startEngine: async () => {
    if (get().busy) return;
    if (!configsEqual(get().draft, get().config)) {
      await get().applyDraft(true);
      return;
    }
    set({ busy: "Starting audio engine…" });
    try {
      const telemetry = await rpc<EngineTelemetry>("engine.start");
      set({ telemetry });
    } catch (e) {
      if (errorCode(e) === "validation_failed") {
        const report = errorData(e)?.report as ValidationReport | undefined;
        if (report) {
          set({ draftValidation: report });
          get().addToast("error", report.issues.find((i) => i.severity === "error")?.message ?? "Configuration is invalid.");
        }
      } else {
        get().addToast("error", errorMessage(e));
      }
      try {
        const telemetry = await rpc<EngineTelemetry>("engine.status");
        set({ telemetry });
      } catch {
        /* ignore */
      }
    } finally {
      set({ busy: null });
    }
  },

  stopEngine: async () => {
    if (get().busy) return;
    set({ busy: "Stopping audio engine…" });
    try {
      const telemetry = await rpc<EngineTelemetry>("engine.stop");
      set({ telemetry });
    } catch (e) {
      get().addToast("error", errorMessage(e));
    } finally {
      set({ busy: null });
    }
  },

  toggleEngine: async () => {
    const s = get().telemetry.status;
    if (s === "running" || s === "starting") await get().stopEngine();
    else await get().startEngine();
  },

  addToast: (level, message) => {
    const id = ++toastSeq;
    set((s) => ({ toasts: [...s.toasts.slice(-4), { id, level, message }] }));
    const ttl = level === "error" ? 9000 : level === "warning" ? 6500 : 4500;
    window.setTimeout(() => {
      set((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) }));
    }, ttl);
  },

  removeToast: (id) => set((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) })),

  handleEvent: (evt) => {
    if (!evt || typeof evt.event !== "string") return;
    switch (evt.event) {
      case "telemetry": {
        set({ telemetry: evt.data as EngineTelemetry });
        break;
      }
      case "devices.changed": {
        const devices = evt.data as DeviceList;
        const dirty = !configsEqual(get().draft, get().config);
        set((s) => ({ devices, draft: dirty ? s.draft : deep(s.config) }));
        scheduleValidation(get);
        break;
      }
      case "xrun": {
        const e = evt.data as XrunEvent;
        set((s) => {
          if (s.xruns.some((x) => x.seq === e.seq)) return {};
          const next = [...s.xruns, e].sort((a, b) => a.seq - b.seq);
          return { xruns: next.slice(-Math.max(s.preferences.xrun_history_limit, 300)) };
        });
        break;
      }
      case "notice": {
        const d = evt.data as { level?: string; message?: string };
        if (d?.message) {
          const level: ToastLevel =
            d.level === "error" ? "error" : d.level === "warning" ? "warning" : d.level === "success" ? "success" : "info";
          get().addToast(level, d.message);
        }
        break;
      }
      default:
        break;
    }
  },

  handleBridge: (state) => {
    if (state.connected) {
      set({ bridgeError: null });
      if (!get().connected && !get().booting) {
        set({ connected: true });
        void get().loadAll().catch((e) => {
          set({ connected: false, bootError: errorMessage(e) });
        });
      }
    } else {
      set({ bridgeError: state.error ?? "Connection to the engine daemon was closed." });
      if (get().connected) {
        set({ connected: false });
      }
    }
  },
}));

/** True when the draft differs from the applied configuration. */
export function hasPendingChanges(state: Pick<AppState, "draft" | "config">): boolean {
  return !configsEqual(state.draft, state.config);
}
