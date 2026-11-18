import type { Size } from "../../island/geometry";

/** The open companion card: the day and its actions on the left, note, reminders or AI usage on the right. */
export const COMPANION_CARD_SIZE: Size = [640, 248, 28];

/** A span of time, short: "0 min", "42 min", "1 h", "3 h 12". */
export function formatSpan(ms: number): string {
  const minutes = Math.floor(Math.max(0, ms) / 60_000);
  if (minutes < 60) return `${minutes} min`;
  const h = Math.floor(minutes / 60);
  const m = minutes % 60;
  return m === 0 ? `${h} h` : `${h} h ${String(m).padStart(2, "0")}`;
}
