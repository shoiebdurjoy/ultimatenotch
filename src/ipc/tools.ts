import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

/** What kind of app is in front. Mirrors `Category` in `src-tauri/src/companion/activity.rs`. */
export type ActivityCategory = "code" | "ai" | "video" | "design" | "browser" | "chat" | "meeting" | "game" | "other";

/** The app in front. Mirrors `Activity` in `src-tauri/src/companion/activity.rs`. */
export interface Activity {
  /** A friendly name ("VS Code"), else the program's own name. */
  app: string;
  category: ActivityCategory;
}

/** The kinds the cleaner knows. */
export type CleanId = "temp" | "crashdumps" | "wer" | "npm" | "pip" | "chrome" | "edge" | "recycle";

/** One kind of thing to clean. Mirrors `CleanItem` in `src-tauri/src/companion/cleaner.rs`. */
export interface CleanItem {
  id: CleanId;
  bytes: number;
  files: number;
  /** Ticked by default: nothing of value is lost. */
  safe: boolean;
  /** The app that must be closed first ("Chrome"); its caches are skipped while it runs. */
  needsClosed: string | null;
}

/** Mirrors `CleanResult` in `src-tauri/src/companion/cleaner.rs`. */
export interface CleanResult {
  freed: number;
  /** Files left: in use, refused, or past the cap. */
  skipped: number;
}

/** What could be cleaned; only kinds whose folders exist. */
export const scanClean = (): Promise<CleanItem[]> => invoke<CleanItem[]>("companion_clean_scan");

/** Cleans these kinds (ids from `scanClean`; unknown ones are ignored). */
export const clean = (ids: readonly string[]): Promise<CleanResult> => invoke<CleanResult>("companion_clean", { ids });

/** The app in front as last announced; null before the first look or with the companion off. */
export const getActivity = (): Promise<Activity | null> => invoke<Activity | null>("companion_activity");

/** Called when the kind of app in front changes (companion on, at the computer). */
export const onActivity = (callback: (activity: Activity) => void): Promise<UnlistenFn> =>
  listen<Activity>("companion://activity", (e) => callback(e.payload));
