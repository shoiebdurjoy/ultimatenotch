import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

/** Mirrors `Window` in `src-tauri/src/companion/claude_usage.rs`. */
export interface ClaudeUsageWindow {
  /** Weighted tokens used in the window (cache reads count a tenth). */
  tokens: number;
  /** 0 to 100: exact from a fresh status line reading, else estimated, else unknown. */
  pct: number | null;
  /** `pct` was estimated from the tokens. */
  estimated: boolean;
  /** When the limit starts again, seconds since 1970. */
  resetsAt: number | null;
}

/** Mirrors `ClaudeUsage` in `src-tauri/src/companion/claude_usage.rs`. */
export interface ClaudeUsage {
  fiveHour: ClaudeUsageWindow;
  week: ClaudeUsageWindow;
  /** A fresh status line reading gave the shares. */
  exact: boolean;
}

/** The week's share passed a new ten. Mirrors `ClaudeStep` in `src-tauri/src/companion/claude_usage.rs`. */
export interface ClaudeStep {
  /** 10, 20, … 100. */
  step: number;
  pct: number;
  estimated: boolean;
}

export const getClaudeUsage = (): Promise<ClaudeUsage> => invoke<ClaudeUsage>("companion_claude_usage");

export const onClaudeUsage = (callback: (usage: ClaudeUsage) => void): Promise<UnlistenFn> =>
  listen<ClaudeUsage>("companion://claude-usage", (e) => callback(e.payload));

export const onClaudeStep = (callback: (step: ClaudeStep) => void): Promise<UnlistenFn> =>
  listen<ClaudeStep>("companion://claude-step", (e) => callback(e.payload));

/**
 * Calibrates the estimates from the shares the Claude app shows (0 to 100);
 * null, or under 1 %, leaves that limit as it was. Resolves to the usage
 * estimated with the new calibration.
 */
export const calibrateClaude = (fiveHour: number | null, week: number | null): Promise<ClaudeUsage> =>
  invoke<ClaudeUsage>("companion_claude_calibrate", { fiveHour, week });
