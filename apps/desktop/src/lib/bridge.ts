// Bridge to the Tauri backend. In a plain browser (vite dev without Tauri) the
// functions report a clear error instead of inventing data.

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export interface EngineEvent {
  event: string;
  data: any;
}

export interface BridgeState {
  connected: boolean;
  error?: string | null;
}

export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export async function rpc<T>(method: string, params: Record<string, unknown> = {}): Promise<T> {
  if (isTauri()) {
    return await invoke<T>("engine_rpc", { method, params });
  }
  // Browser development mode: Vite proxies to the real daemon Unix socket via
  // the development-only middleware in vite.config.ts. In a packaged app the
  // Tauri branch above is always used.
  let response: Response;
  try {
    response = await fetch("/__a4l/rpc", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ method, params }),
    });
  } catch {
    throw {
      code: "io_error",
      message: "The ASIO4LINUX engine daemon is not reachable. Launch the desktop application or run `a4l-engine daemon`.",
    };
  }
  const payload = (await response.json().catch(() => null)) as { ok?: boolean; result?: T; error?: { code: string; message: string; data?: unknown } } | null;
  if (!payload) {
    throw { code: "io_error", message: "The engine bridge returned an invalid response." };
  }
  if (!payload.ok) {
    throw payload.error ?? { code: "io_error", message: "The engine bridge is not available in this browser session." };
  }
  return payload.result as T;
}

export async function subscribeEngine(
  onEvent: (evt: EngineEvent) => void,
  onBridge: (state: BridgeState) => void,
): Promise<() => void> {
  if (!isTauri()) {
    const source = new EventSource("/__a4l/events");
    let opened = false;
    source.onopen = () => {
      /* wait for the server's "ready" event before reporting connected */
    };
    source.addEventListener("ready", () => {
      opened = true;
      onBridge({ connected: true, error: null });
    });
    source.onmessage = (e) => {
      try {
        const evt = JSON.parse(e.data) as EngineEvent;
        if (evt && typeof evt.event === "string") onEvent(evt);
      } catch {
        /* ignore malformed event */
      }
    };
    source.addEventListener("bridge-error", (e) => {
      let message = "Engine daemon is not reachable.";
      try {
        message = (JSON.parse((e as MessageEvent).data) as { message?: string }).message ?? message;
      } catch {
        /* ignore */
      }
      if (opened) onBridge({ connected: false, error: message });
    });
    source.onerror = () => {
      if (opened) {
        opened = false;
        onBridge({ connected: false, error: "Connection to the engine daemon was closed. Reconnecting…" });
      }
    };
    return () => source.close();
  }
  const unlistenEvent: UnlistenFn = await listen<EngineEvent>("a4l-event", (e) => onEvent(e.payload));
  const unlistenBridge: UnlistenFn = await listen<BridgeState>("a4l-bridge", (e) => onBridge(e.payload));
  return () => {
    unlistenEvent();
    unlistenBridge();
  };
}

export type DialogFilter = { name: string; extensions: string[] };

export async function pickSavePath(defaultPath: string, filters?: DialogFilter[]): Promise<string | null> {
  if (!isTauri()) return null;
  try {
    const { save } = await import("@tauri-apps/plugin-dialog");
    const res = await save({ defaultPath, filters });
    return typeof res === "string" ? res : null;
  } catch {
    return null;
  }
}

export async function pickOpenPath(filters?: DialogFilter[]): Promise<string | null> {
  if (!isTauri()) return null;
  try {
    const { open } = await import("@tauri-apps/plugin-dialog");
    const res = await open({ multiple: false, directory: false, filters });
    return typeof res === "string" ? res : null;
  } catch {
    return null;
  }
}
