import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type Shortcut = "Alt+Espace" | "Ctrl+Alt+Espace" | "Ctrl+Maj+Espace" | "Alt+Q";
/** A shortcut people record (mirrors `Hotkey` in `src-tauri/src/settings.rs`): `key` 0 for none. */
export interface Hotkey {
  ctrl: boolean;
  alt: boolean;
  shift: boolean;
  win: boolean;
  /** Windows' virtual-key code. */
  key: number;
  label: string;
  /** A key alone pressed twice in a row (Ctrl, Ctrl). */
  double: boolean;
}
export const SHORTCUTS: Shortcut[] = ["Alt+Espace", "Ctrl+Alt+Espace", "Ctrl+Maj+Espace", "Alt+Q"];

/** The interface's language: Windows' display language, or one chosen. */
export type Language = "system" | "fr" | "en";

/** Mirrors `Pet` in `src-tauri/src/settings.rs`. */
export interface PetSettings {
  kind: string;
  theme: string;
  name: string;
  /** In the pill beside the clock. */
  pill: "always" | "news" | "never";
  persona: "auto" | "friend" | "coach" | "jester";
  /** How often it moves on its own. */
  tempo: "calm" | "normal" | "lively";
  /** Speech bubbles in the card. */
  speech: boolean;
}

/** Mirrors `Settings` in `src-tauri/src/settings.rs`. */
export interface Settings {
  version: number;
  general: {
    startWithWindows: boolean;
    /** A monitor's name; null for the primary monitor. */
    screen: string | null;
    hideInFullscreen: boolean;
    openOnHover: boolean;
    /** Closed, the island lets clicks go to the window under it; it opens when the pointer rests on it. */
    passThrough: boolean;
    islandShortcut: Hotkey;
    motion: "system" | "reduced" | "full";
    /** The island's colour. */
    theme: Theme;
    /** Over a fullscreen game: a slim strip with the PC's load instead of hiding. */
    gameStrip: boolean;
    /** Where along the top edge the island sits. */
    position: "left" | "center" | "right";
    /** Looks for a new version now and then. */
    checkUpdates: boolean;
    language: Language;
    /** The island drawn bigger: everything in it scales together. */
    islandSize: "default" | "big" | "bigger";
  };
  /** The island's tabs: their order (empty: the default one) and the hidden ones. */
  tabs: { order: string[]; hidden: string[] };
  /** iCal links (secret), and how long before a meeting the island says so. */
  calendar: { links: string[]; remindMinutes: number };
  /** AI agents: answering their permissions from the island; Claude Code offered once. */
  agents: { approve: boolean; claudeAsked: boolean; usage: boolean; sound: boolean };
  launcher: { enabled: boolean; shortcut: Shortcut; indexFiles: boolean };
  media: { lyrics: boolean; netease: boolean; lyricsOffsetMs: number };
  notifications: { enabled: boolean; peek: boolean };
  clipboard: { enabled: boolean };
  peeks: { power: boolean; audioDevice: boolean; bluetooth: boolean; capsLock: boolean; volume: boolean; mic: boolean };
  shelf: { keep: boolean };
  /** The Widgets and Web tabs. */
  widgets: { clocks: string[]; city: { name: string; lat: number; lon: number } | null; sites: { name: string; url: string }[]; twitch: string; youtube: string; obs: { enabled: boolean; port: number; password: string }; wallpaper: string; dock: boolean; hideTaskbar: boolean; dockApps: string[]; dockTheme: "black" | "graphite" | "glass"; dockSize: "small" | "medium" | "large"; dockAutoHide: boolean; desk: DeskWidget[]; deskHidden: boolean };
  /** The desktop companion: an orb in the resting pill whose mood follows what happens. */
  companion: { enabled: boolean; nudges: boolean; nudgeMinutes: number; network: boolean; agentReminders: boolean; usageAlerts: boolean; greetings: boolean; summaries: boolean; bedtime: number | null; health: boolean; appCheck: boolean; appCheckMinutes: number; distractions: string[]; nightLight: boolean; pet: PetSettings; weeklySteps: boolean; cpuHigh: number; memoryHigh: number; gpuHigh: number };
}

/** Mirrors `DeskWidget` in `src-tauri/src/settings.rs`. */
export interface DeskWidget {
  id: string;
  kind: DeskKind;
  x?: number | null;
  y?: number | null;
}

export type DeskKind = "clock" | "weather" | "calendar" | "stats" | "todos" | "media" | "focus";

export type Theme = "black" | "graphite" | "midnight" | "glass";

/** Mirrors `MonitorInfo` in `src-tauri/src/island/mod.rs`. */
export interface Monitor {
  name: string;
  width: number;
  height: number;
  primary: boolean;
}

/** The defaults, as the backend has them, until it answers. */
export const DEFAULT_SETTINGS: Settings = {
  version: 1,
  general: { startWithWindows: false, screen: null, hideInFullscreen: true, openOnHover: true, passThrough: true, islandShortcut: { ctrl: true, alt: true, shift: false, win: false, key: 0x49, label: "Ctrl+Alt+I", double: false }, motion: "system", checkUpdates: true, language: "system", islandSize: "default", theme: "black", gameStrip: false, position: "center" },
  tabs: { order: [], hidden: [] },
  calendar: { links: [], remindMinutes: 10 },
  agents: { approve: true, claudeAsked: false, usage: true, sound: true },
  launcher: { enabled: true, shortcut: "Alt+Espace", indexFiles: true },
  media: { lyrics: true, netease: false, lyricsOffsetMs: 0 },
  notifications: { enabled: true, peek: true },
  clipboard: { enabled: true },
  peeks: { power: true, audioDevice: true, bluetooth: true, capsLock: true, volume: true, mic: true },
  shelf: { keep: false },
  widgets: { clocks: [], city: null, sites: [], twitch: "", youtube: "", obs: { enabled: false, port: 4455, password: "" }, wallpaper: "", dock: false, hideTaskbar: false, dockApps: ["File Explorer", "Google Chrome", "Claude", "Antigravity", "Spotify", "Discord"], dockTheme: "black", dockSize: "medium", dockAutoHide: true, desk: [], deskHidden: false },
  companion: { enabled: false, nudges: true, nudgeMinutes: 60, network: true, agentReminders: true, usageAlerts: true, greetings: true, summaries: true, bedtime: null, health: true, appCheck: true, appCheckMinutes: 45, distractions: ["youtube", "instagram", "facebook", "tiktok", "netflix", "reddit"], nightLight: true, pet: { kind: "pup", theme: "cream", name: "Biscuit", pill: "always", persona: "auto", tempo: "normal", speech: true }, weeklySteps: true, cpuHigh: 90, memoryHigh: 90, gpuHigh: 90 },
};

/**
 * The settings with every section and field present: what the backend
 * sends, completed from the defaults. A backend older than the interface
 * (in development, the interface reloads before the backend is rebuilt)
 * never leaves a section undefined.
 */
export function completeSettings(sent: Partial<Settings> | null | undefined): Settings {
  const out: Record<string, unknown> = {};
  for (const [key, fallback] of Object.entries(DEFAULT_SETTINGS)) {
    const value = (sent as Record<string, unknown> | null | undefined)?.[key];
    const isSection = typeof fallback === "object" && fallback !== null && !Array.isArray(fallback);
    out[key] = isSection && typeof value === "object" && value !== null ? { ...fallback, ...value } : (value ?? fallback);
  }
  return out as unknown as Settings;
}

export const getSettings = () => invoke<Settings>("settings_get").then(completeSettings);
export const saveSettings = (settings: Settings) => invoke<void>("settings_set", { settings });
export const openSettings = () => invoke<void>("settings_open");
export const getMonitors = () => invoke<Monitor[]>("settings_monitors");
/** The launcher shortcut held now (null when none could be). */
export const getHeldShortcut = () => invoke<Shortcut | null>("launcher_shortcut");

export function onSettings(callback: (settings: Settings) => void): Promise<UnlistenFn> {
  return listen<Settings>("settings://changed", (event) => callback(completeSettings(event.payload)));
}
