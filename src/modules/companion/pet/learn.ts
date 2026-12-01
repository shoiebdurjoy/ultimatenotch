/**
 * What the pet learns about you, from the companion's history (kept on this
 * PC): your best focus hours, the hour you drift, when you usually start,
 * how often you follow its nudges. Pure, so it is tested; recomputed daily.
 */
import type { CompanionDay } from "../../../ipc/companion";
import type { Persona } from "./lines";

export interface Learned {
  /** Days with enough detail to learn from. */
  days: number;
  /** The first of your two best focus hours (0-23). */
  peakStart: number | null;
  /** The hour you are most often distracted. */
  distractHour: number | null;
  /** The hour you usually start. */
  usualStart: number | null;
  /** Share of break nudges you follow (0-1). */
  acceptRate: number | null;
  lateNights: number;
}

/** Below this, it keeps quiet about patterns: fifteen days make a habit. */
export const MIN_DAYS = 15;
const LATE_MS = 15 * 60_000;

export function learn(history: readonly CompanionDay[]): Learned {
  const days = history.filter((d) => d.hours?.length === 24);
  const out: Learned = { days: days.length, peakStart: null, distractHour: null, usualStart: null, acceptRate: null, lateNights: history.filter((d) => d.lateMs > LATE_MS).length };
  if (days.length < MIN_DAYS) return out;

  const avg = (pick: (d: CompanionDay) => number[] | undefined) =>
    Array.from({ length: 24 }, (_, h) => days.reduce((n, d) => n + (pick(d)?.[h] ?? 0), 0) / days.length);
  const active = avg((d) => d.hours);
  const distract = avg((d) => d.distractHours);

  let best = -1;
  for (let h = 0; h < 23; h++) {
    const focus = active[h] + active[h + 1] - (distract[h] + distract[h + 1]);
    if (focus > best) {
      best = focus;
      out.peakStart = h;
    }
  }
  const worst = distract.reduce((b, v, h) => (v > distract[b] ? h : b), 0);
  // Five minutes a day on average is a habit worth naming.
  out.distractHour = distract[worst] >= 5 ? worst : null;

  const starts = days.map((d) => d.firstActive).filter((m): m is number => m !== null).map((m) => Math.floor(m / 60)).sort((a, b) => a - b);
  out.usualStart = starts.length ? starts[Math.floor(starts.length / 2)] : null;

  const done = days.reduce((n, d) => n + (d.nudgesDone ?? 0), 0);
  const snoozed = days.reduce((n, d) => n + (d.nudgesSnoozed ?? 0), 0);
  out.acceptRate = done + snoozed > 0 ? done / (done + snoozed) : null;
  return out;
}

/** Auto personality: a friend at night, a coach at your weak hour or when you drift, a jester otherwise. */
export function autoPersona(l: Learned, hour: number, distracted: boolean): Persona {
  if (hour >= 22 || hour < 6) return "friend";
  if (distracted) return "coach";
  if (l.distractHour !== null && Math.abs(hour - l.distractHour) <= 1) return "coach";
  return "jester";
}
