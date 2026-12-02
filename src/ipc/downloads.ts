import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

/** Mirrors `Item` in `src-tauri/src/downloads.rs`. */
export interface DownloadItem {
  id: number;
  url: string;
  name: string;
  path: string;
  size: number | null;
  done: number;
  /** Bytes a second. */
  speed: number;
  connections: number;
  /** "pending" waits for the user to confirm name, folder and category. */
  state: "pending" | "queued" | "running" | "paused" | "done" | "failed";
  error: string | null;
  /** A stream: `done` and `size` count parts, not bytes. */
  hls: boolean;
  added: number;
  /** "Compressed", "Video", "Music", "Programs", "Documents" or "General". */
  category: string;
  /** Why a running download is slow right now, if known. */
  note?: string | null;
}

/** Mirrors `Config` in `src-tauri/src/downloads.rs`. */
export interface DownloadsConfig {
  folder: string;
  ask: boolean;
  categories: boolean;
  /** Speed limit for all downloads together, bytes a second; 0 is none. */
  limit: number;
  /** Spread connections across every connected network link (Ethernet + Wi-Fi). */
  links: boolean;
}

/** Speed limits offered, bytes a second (0: none). */
export const LIMITS = [0, 1, 2, 5, 10, 25, 50].map((mb) => mb * 1024 * 1024);

export const CATEGORIES = ["General", "Compressed", "Video", "Music", "Programs", "Documents"] as const;

/** Mirrors `FoundMedia` in `src-tauri/src/downloads.rs`. */
export interface FoundMedia {
  url: string;
  kind: "video" | "audio" | "stream";
  name: string;
}

export const getDownloads = () => invoke<DownloadItem[]>("downloads_list");
export const addDownload = (url: string, connections?: number) => invoke<number>("downloads_add", { url, connections });
export const pauseDownload = (id: number) => invoke<void>("downloads_pause", { id });
export const resumeDownload = (id: number) => invoke<void>("downloads_resume", { id });
export const removeDownload = (id: number, del: boolean) => invoke<void>("downloads_remove", { id, delete: del });
export const revealDownload = (id: number) => invoke<void>("downloads_reveal", { id });
export const confirmDownload = (id: number, name: string, folder: string, category: string, start: boolean) =>
  invoke<void>("downloads_confirm", { id, name, folder, category, start });
export const getDownloadsConfig = () => invoke<DownloadsConfig>("downloads_config");
export const setDownloadsConfig = (config: DownloadsConfig) => invoke<void>("downloads_set_config", { config });
export const categoryFolder = (category: string) => invoke<string>("downloads_target", { category });
export const freeSpace = (folder: string) => invoke<number | null>("downloads_space", { folder });
export const findMedia = (url: string) => invoke<FoundMedia[]>("downloads_find", { url });

/** A download waits for its confirmation: the island opens on it. */
export function onConfirm(callback: (id: number) => void): Promise<UnlistenFn> {
  return listen<number>("downloads://confirm", (e) => callback(e.payload));
}

/** The folder part of a Windows or POSIX path. */
export function folderOf(path: string): string {
  const i = Math.max(path.lastIndexOf("\\"), path.lastIndexOf("/"));
  return i > 0 ? path.slice(0, i) : path;
}

export function onDownloads(callback: (items: DownloadItem[]) => void): Promise<UnlistenFn> {
  return listen<DownloadItem[]>("downloads://changed", (e) => callback(e.payload));
}

/** "12.4 MB", "1.2 GB". */
export function bytes(n: number): string {
  if (n < 1024) return `${n} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let v = n / 1024;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v >= 100 ? v.toFixed(0) : v.toFixed(1)} ${units[i]}`;
}

/** "3 min", "12 s"; null when unknown. */
export function eta(left: number, speed: number): string | null {
  if (speed <= 0 || left <= 0) return null;
  const s = Math.round(left / speed);
  if (s < 60) return `${s} s`;
  if (s < 3600) return `${Math.round(s / 60)} min`;
  return `${Math.floor(s / 3600)} h ${Math.round((s % 3600) / 60)} min`;
}
