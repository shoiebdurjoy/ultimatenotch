import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

/** Mirrors `Download` in `src-tauri/src/companion/pcwatch.rs`. */
export interface PcDownload {
  name: string;
  bytes: number;
  /** Bytes a second. */
  bps: number;
}

/** Mirrors `Export` in `src-tauri/src/companion/pcwatch.rs`. */
export interface PcExport {
  app: string;
  minutes: number;
}

/** Mirrors `Live` in `src-tauri/src/companion/pcwatch.rs`. */
export interface PcLive {
  downBps: number;
  upBps: number;
  gpu: number | null;
  pingMs: number | null;
  downloads: PcDownload[];
  exports: PcExport[];
  camera: boolean;
  mic: boolean;
}

/** Mirrors `SpeedTest` in `src-tauri/src/companion/pcwatch.rs`. */
export interface SpeedTest {
  downMbps: number;
  upMbps: number;
  pingMs: number;
}

export interface DownloadDone {
  name: string;
  bytes: number;
}

export interface SlowConnection {
  pingMs: number | null;
  lost: number;
}

/** The latest look at the PC; asking keeps it updating every second. */
export const getPcLive = (watch = false) => invoke<PcLive>("companion_pc_live", { watch });
/** About 10 seconds, against Cloudflare's public speed test. */
export const runSpeedTest = () => invoke<SpeedTest>("companion_speed_test");

export const onDownloadDone = (callback: (d: DownloadDone) => void): Promise<UnlistenFn> =>
  listen<DownloadDone>("companion://download", (e) => callback(e.payload));
export const onExportDone = (callback: (e: PcExport) => void): Promise<UnlistenFn> =>
  listen<PcExport>("companion://export", (e) => callback(e.payload));
export const onSlowConnection = (callback: (s: SlowConnection) => void): Promise<UnlistenFn> =>
  listen<SlowConnection>("companion://slow", (e) => callback(e.payload));

/** "12.3 MB/s", "840 KB/s". */
export function rate(bps: number): string {
  return bps >= 1e6 ? `${(bps / 1e6).toFixed(1)} MB/s` : `${Math.round(bps / 1e3)} KB/s`;
}

/** Megabits a second, as speed tests and internet plans count them. */
export function mbit(bps: number): string {
  const m = (bps * 8) / 1e6;
  return m >= 10 ? `${Math.round(m)} Mbps` : `${m.toFixed(1)} Mbps`;
}

export function size(bytes: number): string {
  return bytes >= 1e9 ? `${(bytes / 1e9).toFixed(2)} GB` : bytes >= 1e6 ? `${(bytes / 1e6).toFixed(1)} MB` : `${Math.max(1, Math.round(bytes / 1e3))} KB`;
}
