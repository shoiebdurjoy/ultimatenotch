/** App rows shown below the sliders before scrolling (2 × 38 px fits inside 376 px max island height). */
export const VISIBLE_ROWS = 2;
/** One app slider row (.ctl-pill = 38 px) and the gap after it. */
const ROW = 38;
const GAP = 6;
/** Height of the 4 top rows (toggles + chips + output + volume/brightness) + gaps + padding. */
const BASE = 224;
/** Full spacious panel height when Wi-Fi / Bluetooth / Ethernet / Audio Outputs drawer is open. */
const DRAWER_HEIGHT = 342;

/**
 * The controls panel: toggles, the output button and the master volume,
 * then the apps, or the spacious drawer while Wi-Fi/Bluetooth/Outputs is open.
 */
export function controlsContentSize(apps: number, outputsOpen = false): [width: number, height: number] {
  if (outputsOpen) return [460, DRAWER_HEIGHT];
  const rows = Math.min(apps, VISIBLE_ROWS);
  if (rows === 0) return [460, BASE];
  // Gap (10) + caption (14) + gap (6) + rows * 38 + (rows - 1) * 6 + list bottom pad (4).
  return [460, BASE + 30 + rows * ROW + (rows - 1) * GAP + 4];
}

/**
 * While the user moves a slider, the value read from the system lags
 * behind: the local one wins until `holdMs` after the last move.
 */
export function shownLevel(system: number, local: { level: number; at: number } | undefined, now: number, holdMs = 1200): number {
  return local && now - local.at < holdMs ? local.level : system;
}

/** A pointer's position on a slider as a level, 0–100. */
export function levelAt(x: number, left: number, width: number): number {
  if (width <= 0) return 0;
  return Math.round(Math.min(Math.max((x - left) / width, 0), 1) * 100);
}
