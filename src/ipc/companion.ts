import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

/** Mirrors `Nudge` in `src-tauri/src/companion.rs`. */
export type NudgeKind = "stretch" | "water" | "eyes";

/** Mirrors `NudgeEvent` in `src-tauri/src/companion.rs`. */
export interface CompanionNudge {
  kind: NudgeKind;
  /** How long the stretch of work has lasted, in ms. */
  streakMs: number;
}

/** Mirrors `Status` in `src-tauri/src/companion.rs`. */
export interface CompanionStatus {
  focusTodayMs: number;
  streakMs: number;
  /** ms since 1970; 0 when not snoozed. */
  snoozedUntil: number;
  breaksToday: number;
  /** ms since 1970; 0 when no focus session runs. */
  focusUntil: number;
  focusSessions: number;
}

/** Mirrors `AwakeState` in `src-tauri/src/companion/awake.rs`. */
export interface AwakeState {
  on: boolean;
  /** ms since 1970; null while on until turned off. */
  until: number | null;
}

/** Mirrors `Reminder` in `src-tauri/src/companion/reminders.rs`. */
export interface Reminder {
  id: number;
  text: string;
  /** ms since 1970. */
  at: number;
  /** Comes back after it fires. */
  repeat: Repeat;
}

export type Repeat = "none" | "daily" | "weekdays" | "weekly";

/** Mirrors `FocusDone` in `src-tauri/src/companion/mod.rs`. */
export interface CompanionFocusDone {
  minutes: number;
  sessionsToday: number;
}

/** Mirrors `NetworkChange` in `src-tauri/src/companion/mod.rs`. */
export interface CompanionNetwork {
  online: boolean;
  /** Back online: how long it was down. */
  downMs: number;
}

export const getCompanionStatus = () => invoke<CompanionStatus>("companion_status");
/** Holds nudges for `minutes`; 0 for the rest of the day. */
export const snoozeCompanion = (minutes: number) => invoke<CompanionStatus>("companion_snooze", { minutes });
export const unsnoozeCompanion = () => invoke<CompanionStatus>("companion_unsnooze");
/** The nudge was followed: a break taken. */
export const companionBreakDone = () => invoke<CompanionStatus>("companion_break_done");

/** The quick note (plain text, kept on this computer). */
export const getCompanionNote = () => invoke<string>("companion_note_get");
export const setCompanionNote = (text: string) => invoke<void>("companion_note_set", { text });

/** One day of the companion's history. Mirrors `Day` in `src-tauri/src/companion/history.rs`. */
export interface CompanionDay {
  date: string;
  focusMs: number;
  breaks: number;
  focusSessions: number;
  agentTasks: number;
  firstActive: number | null;
  lastActive: number | null;
  lateMs: number;
  distractingMs: number;
  /** ms per app (its program's name). */
  apps: Record<string, number>;
  /** Active minutes per hour of the day (24); absent on days recorded before learning. */
  hours?: number[];
  /** Distracted minutes per hour of the day (24). */
  distractHours?: number[];
  nudgesDone?: number;
  nudgesSnoozed?: number;
}

/** Mirrors `Moment` in `src-tauri/src/companion/moments.rs`. */
export type CompanionMoment = "morning" | "late" | "windDown" | "bedtime" | "summary" | "weekly" | "nightLight";

/** Mirrors `Distraction` in `src-tauri/src/companion/mod.rs`. */
export interface CompanionDistraction {
  minutes: number;
  what: string;
}

/** Mirrors `HealthAlert` in `src-tauri/src/companion/health.rs`. */
export interface CompanionHealth {
  kind: "cpu" | "memory" | "disk" | "gpu";
  /** Percent; gigabytes left for the disk. */
  value: number;
}

export const getHistory = (count: number) => invoke<CompanionDay[]>("companion_history", { count });
export const companionAgentDone = () => invoke<void>("companion_agent_done");
/** Opens Windows' Night light settings. */
export const openNightLight = () => invoke<void>("companion_night_light");
/** The apps with unsaved changes now, one entry per window. */
export const getUnsaved = () => invoke<string[]>("companion_unsaved");
export const onMoment = (callback: (moment: CompanionMoment) => void): Promise<UnlistenFn> =>
  listen<CompanionMoment>("companion://moment", (e) => callback(e.payload));
export const onDistraction = (callback: (d: CompanionDistraction) => void): Promise<UnlistenFn> =>
  listen<CompanionDistraction>("companion://distraction", (e) => callback(e.payload));
/** How the pet feels. Mirrors `Feeling` in `src-tauri/src/companion/feeling.rs`. */
export type Feeling = "crying" | "angry" | "sad" | "tired" | "proud" | "happy" | "bored" | "calm";
export const getFeeling = () => invoke<Feeling | null>("companion_feeling");
export const onFeeling = (callback: (f: Feeling) => void): Promise<UnlistenFn> =>
  listen<Feeling>("companion://feeling", (e) => callback(e.payload));

/** Mirrors `Drift` in `src-tauri/src/companion/mod.rs`. */
export interface CompanionDrift {
  workMin: number;
  activeMin: number;
}
export const onDrift = (callback: (d: CompanionDrift) => void): Promise<UnlistenFn> =>
  listen<CompanionDrift>("companion://drift", (e) => callback(e.payload));
export const onHealth = (callback: (h: CompanionHealth) => void): Promise<UnlistenFn> =>
  listen<CompanionHealth>("companion://health", (e) => callback(e.payload));

/** Starts a focus session (0 ends it). */
export const focusCompanion = (minutes: number) => invoke<CompanionStatus>("companion_focus", { minutes });
/** Keeps the PC awake: null off, 0 until turned off. */
export const setAwake = (minutes: number | null) => invoke<AwakeState>("companion_awake", { minutes });
export const getAwake = () => invoke<AwakeState>("companion_awake_state");
export const getReminders = () => invoke<Reminder[]>("companion_reminders");
export const addReminder = (text: string, at: number, repeat: Repeat = "none") => invoke<Reminder[]>("companion_remind", { text, at, repeat });
export const removeReminder = (id: number) => invoke<Reminder[]>("companion_reminder_remove", { id });

export const onAwake = (callback: (state: AwakeState) => void): Promise<UnlistenFn> =>
  listen<AwakeState>("companion://awake", (e) => callback(e.payload));
export const onFocusDone = (callback: (done: CompanionFocusDone) => void): Promise<UnlistenFn> =>
  listen<CompanionFocusDone>("companion://focus", (e) => callback(e.payload));
export const onReminder = (callback: (reminder: Reminder) => void): Promise<UnlistenFn> =>
  listen<Reminder>("companion://reminder", (e) => callback(e.payload));
export const onNetwork = (callback: (change: CompanionNetwork) => void): Promise<UnlistenFn> =>
  listen<CompanionNetwork>("companion://network", (e) => callback(e.payload));

export function onCompanionNudge(callback: (nudge: CompanionNudge) => void): Promise<UnlistenFn> {
  return listen<CompanionNudge>("companion://nudge", (event) => callback(event.payload));
}
