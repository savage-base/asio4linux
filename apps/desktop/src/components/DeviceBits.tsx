import { Bluetooth, Cable, CircuitBoard, MonitorSpeaker, Radio, Speaker, Usb, type LucideIcon } from "lucide-react";
import type { AudioDevice } from "../lib/types";

export function deviceIcon(kind: AudioDevice["kind"]): LucideIcon {
  switch (kind) {
    case "usb":
      return Usb;
    case "professional":
      return Cable;
    case "onboard":
      return CircuitBoard;
    case "hdmi":
      return MonitorSpeaker;
    case "bluetooth":
      return Bluetooth;
    case "virtual":
      return Radio;
    default:
      return Speaker;
  }
}
