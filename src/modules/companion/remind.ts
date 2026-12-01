/**
 * Reminders typed in the launcher: "remind me in 20 min to call mom",
 * "remind me to stretch at 3pm", "rappelle-moi dans 10 min de…". Pure, so
 * the launcher can offer one as you type.
 */
import { parseDuration } from "../timer/duration";
import { normalize } from "../launcher/search";
import type { Repeat } from "../../ipc/companion";

export interface ReminderRequest {
  text: string;
  /** When it is due (ms since 1970). */
  at: number;
  repeat: Repeat;
}

/** "every day", "every weekday", "every week" (and in French), anywhere. */
const REPEATS: [RegExp, Repeat][] = [
  [/\s*\b(?:every\s+weekdays?|on\s+weekdays|en\s+semaine|chaque\s+jour\s+de\s+semaine)\b/i, "weekdays"],
  [/\s*\b(?:every\s+day|daily|each\s+day|tous\s+les\s+jours|chaque\s+jour)\b/i, "daily"],
  [/\s*\b(?:every\s+week|weekly|each\s+week|chaque\s+semaine|toutes\s+les\s+semaines)\b/i, "weekly"],
];

/** The repeat asked for, and the text without it. */
export function takeRepeat(text: string): [string, Repeat] {
  for (const [re, repeat] of REPEATS) {
    if (re.test(text)) return [text.replace(re, "").replace(/\s{2,}/g, " ").trim(), repeat];
  }
  return [text, "none"];
}

const LEAD = /^\s*(?:remind\s+me|rappelle[\s-]?moi)\b[\s,:]*/i;
const LINK = String.raw`(?:to|that|de|d'|que|qu'|:|-)`;
const CLOCK = String.raw`(\d{1,2})(?:[:h.](\d{2}))?\s*(am|pm)?`;

/** A duration as the timer reads it ("20 min", "1h30"). */
function duration(text: string): number | null {
  return parseDuration(normalize(text).trim(), true);
}

/** The next time the clock shows `hour:minute`: today, or tomorrow when it has passed. */
function nextClock(now: number, hour: string, minute: string | undefined, half: string | undefined): number | null {
  let h = Number(hour);
  const m = minute === undefined ? 0 : Number(minute);
  const ampm = half?.toLowerCase();
  if (ampm === "pm" && h < 12) h += 12;
  if (ampm === "am" && h === 12) h = 0;
  if (h > 23 || m > 59) return null;
  const at = new Date(now);
  at.setHours(h, m, 0, 0);
  if (at.getTime() <= now) at.setDate(at.getDate() + 1);
  return at.getTime();
}

function clean(text: string): string {
  return text.trim().replace(/[.!?,;]+$/, "").trim();
}

export function reminderRequest(query: string, now = Date.now()): ReminderRequest | null {
  const lead = LEAD.exec(query);
  if (!lead) return null;
  const [rest, repeat] = takeRepeat(query.slice(lead[0].length).trim());
  if (!rest) return null;

  const done = (text: string, at: number | null): ReminderRequest | null => {
    const what = clean(text);
    return what && at !== null && at > now ? { text: what, at, repeat } : null;
  };

  // "in 20 min to call mom"
  let m = new RegExp(String.raw`^(?:in|dans)\s+(.+?)\s+${LINK}\s*(.+)$`, "i").exec(rest);
  if (m) {
    const ms = duration(m[1]);
    if (ms !== null) return done(m[2], now + ms);
  }
  // "at 16:30 to send the report"
  m = new RegExp(String.raw`^(?:at|à|a)\s+${CLOCK}\s+${LINK}?\s*(.+)$`, "i").exec(rest);
  if (m) return done(m[4], nextClock(now, m[1], m[2], m[3]));
  // "to drink water in 45 min"
  m = new RegExp(String.raw`^(?:to\s+|de\s+|d')?(.+?)\s+(?:in|dans)\s+(.+)$`, "i").exec(rest);
  if (m) {
    const ms = duration(m[2]);
    if (ms !== null) return done(m[1], now + ms);
  }
  // "to stretch at 3pm"
  m = new RegExp(String.raw`^(?:to\s+|de\s+|d')?(.+?)\s+(?:at|à)\s+${CLOCK}$`, "i").exec(rest);
  if (m) return done(m[1], nextClock(now, m[2], m[3], m[4]));
  return null;
}
