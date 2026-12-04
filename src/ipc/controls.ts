import { invoke } from "@tauri-apps/api/core";

export type RadioKind = "wifi" | "bluetooth";

/** Mirrors `Controls` in `src-tauri/src/controls.rs`. */
export interface Controls {
  radios: { kind: RadioKind; on: boolean }[];
  outputs: { id: string; name: string; form: "headphones" | "headset" | "speakers" | "other"; default: boolean }[];
  volume: { level: number; muted: boolean } | null;
  apps: { key: string; name: string; icon: string; level: number; muted: boolean }[];
}

export const getControls = () => invoke<Controls>("controls_state");
export const setRadio = (kind: RadioKind, on: boolean) => invoke<void>("controls_set_radio", { kind, on });
export const setOutput = (id: string) => invoke<void>("controls_set_output", { id });
export const setVolume = (level: number) => invoke<void>("controls_set_volume", { level });
export const setMute = (muted: boolean) => invoke<void>("controls_set_mute", { muted });
export const setAppVolume = (key: string, level: number) => invoke<void>("controls_set_app_volume", { key, level });
export const setAppMute = (key: string, muted: boolean) => invoke<void>("controls_set_app_mute", { key, muted });

export type PowerMode = "efficiency" | "balanced" | "performance";

export interface DisplayBrightness {
  id: number;
  name: string;
  level: number;
}

/** Mirrors `Screen` in `src-tauri/src/controls.rs`. */
export interface Screen {
  /** null when no monitor lets software change it (DDC/CI off). */
  brightness: number | null;
  displays: DisplayBrightness[];
  warmth: number;
  power: PowerMode | null;
}

export const getScreen = () => invoke<Screen>("controls_screen");
export const setBrightness = (level: number) => invoke<void>("controls_set_brightness", { level });
export const setDisplayBrightness = (id: number, level: number) => invoke<void>("controls_set_display_brightness", { id, level });
export const setWarmth = (level: number) => invoke<void>("controls_set_warmth", { level });
export const setPower = (mode: PowerMode) => invoke<void>("controls_set_power", { mode });

export interface EthernetInfo {
  name: string;
  up: boolean;
  ip: string | null;
  speedMbps: number | null;
}

export interface WifiNetwork {
  ssid: string;
  signal: number;
  connected: boolean;
  secured: boolean;
}

export interface NetworkPanel {
  ethernet: EthernetInfo | null;
  wifiSsid: string | null;
  wifiSignal: number | null;
  wifiIp: string | null;
  wifiNetworks: WifiNetwork[];
}

export interface BtDevice {
  name: string;
  connected: boolean;
  battery: number | null;
}

export const getNetwork = () => invoke<NetworkPanel>("controls_network");
export const connectWifi = (ssid: string) => invoke<void>("controls_wifi_connect", { ssid });
export const getBluetoothDevices = () => invoke<BtDevice[]>("controls_bluetooth_devices");
export const openWindowsSettings = (page: "wifi" | "ethernet" | "bluetooth" | "sound") =>
  invoke<void>("controls_open_settings", { page });
