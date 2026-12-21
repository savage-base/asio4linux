import { useEffect, useState } from "react";

export interface UiPrefs {
  /** How long the peak-hold marker stays on channel meters (ms). */
  meterHoldMs: number;
  /** Show a numeric peak readout under each meter. */
  showMeterDb: boolean;
}

const STORAGE_KEY = "asio4linux.ui-prefs.v1";
const DEFAULTS: UiPrefs = { meterHoldMs: 1500, showMeterDb: true };
const EVENT = "a4l-ui-prefs";

export function getUiPrefs(): UiPrefs {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (!raw) return { ...DEFAULTS };
    const parsed = JSON.parse(raw) as Partial<UiPrefs>;
    return {
      meterHoldMs: [500, 1500, 3000, 6000].includes(Number(parsed.meterHoldMs)) ? Number(parsed.meterHoldMs) : DEFAULTS.meterHoldMs,
      showMeterDb: typeof parsed.showMeterDb === "boolean" ? parsed.showMeterDb : DEFAULTS.showMeterDb,
    };
  } catch {
    return { ...DEFAULTS };
  }
}

export function setUiPrefs(next: UiPrefs) {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(next));
  } catch {
    /* ignore quota / privacy errors */
  }
  window.dispatchEvent(new CustomEvent(EVENT));
}

export function resetUiPrefs(): UiPrefs {
  const d = { ...DEFAULTS };
  setUiPrefs(d);
  return d;
}

export function useUiPrefs(): [UiPrefs, (next: UiPrefs) => void, () => void] {
  const [prefs, setPrefs] = useState<UiPrefs>(() => getUiPrefs());
  useEffect(() => {
    const onChange = () => setPrefs(getUiPrefs());
    window.addEventListener(EVENT, onChange);
    window.addEventListener("storage", onChange);
    return () => {
      window.removeEventListener(EVENT, onChange);
      window.removeEventListener("storage", onChange);
    };
  }, []);
  return [prefs, (n) => { setUiPrefs(n); setPrefs(n); }, () => setPrefs(resetUiPrefs())];
}
