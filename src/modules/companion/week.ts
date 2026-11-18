/**
 * The week in review, from the companion's history: focus per day, the
 * best day, the change from the week before, breaks, sessions, agent tasks,
 * late nights, distractions, the apps that had your time, and one tip.
 */
import type { CompanionDay } from "../../ipc/companion";

export type Tip = "start" | "late" | "breaks" | "distracting" | "up" | "down" | "steady";

export interface WeekReview {
  /** The last seven days, oldest first; a day without history is zero. */
  days: { date: string; focusMs: number }[];
  totalMs: number;
  prevTotalMs: number;
  /** Change from the week before, in percent; null without a week before. */
  changePct: number | null;
  activeDays: number;
  /** Average per day worked. */
  avgMs: number;
  best: { date: string; focusMs: number } | null;
  sessions: number;
  breaks: number;
  agentTasks: number;
  /** Days with more than a quarter of an hour after midnight. */
  lateNights: number;
  distractingMs: number;
  /** [app, ms], the biggest first. */
  topApps: [string, number][];
  tip: Tip;
}

const LATE_NIGHT_MS = 15 * 60_000;

const APP_NAMES: Record<string, string> = {
  code: "VS Code",
  chrome: "Chrome",
  msedge: "Edge",
  firefox: "Firefox",
  brave: "Brave",
  windowsterminal: "Terminal",
  explorer: "Explorer",
  antigravity: "Antigravity",
  cursor: "Cursor",
  slack: "Slack",
  discord: "Discord",
  teams: "Teams",
  "ms-teams": "Teams",
  spotify: "Spotify",
  winword: "Word",
  excel: "Excel",
  powerpnt: "PowerPoint",
  outlook: "Outlook",
  olk: "Outlook",
  notepad: "Notepad",
  photoshop: "Photoshop",
  "adobe premiere pro": "Premiere Pro",
  afterfx: "After Effects",
  claude: "Claude",
  codex: "Codex",
  resolve: "DaVinci Resolve",
  "adobe media encoder": "Media Encoder",
  illustrator: "Illustrator",
  blender: "Blender",
  figma: "Figma",
  other: "Other",
};

/** A program's name as people say it: "Code" → "VS Code". */
export function appName(exe: string): string {
  return APP_NAMES[exe.toLowerCase()] ?? exe;
}

/** "YYYY-MM-DD" in local time. */
export function dateKey(date: Date): string {
  const p = (n: number) => String(n).padStart(2, "0");
  return `${date.getFullYear()}-${p(date.getMonth() + 1)}-${p(date.getDate())}`;
}

/** `count` calendar days ending `offset` days before `today`, oldest first. */
function lastDays(today: Date, count: number, offset = 0): string[] {
  return Array.from({ length: count }, (_, i) => {
    const d = new Date(today);
    d.setDate(d.getDate() - (count - 1 - i + offset));
    return dateKey(d);
  });
}

export function weekReview(history: readonly CompanionDay[], today = new Date()): WeekReview {
  const byDate = new Map(history.map((d) => [d.date, d]));
  const dates = lastDays(today, 7);
  const week = dates.map((date) => byDate.get(date));
  const prev = lastDays(today, 7, 7).map((date) => byDate.get(date));
  const days = dates.map((date, i) => ({ date, focusMs: week[i]?.focusMs ?? 0 }));
  const present = week.filter((d): d is CompanionDay => d !== undefined);
  const sum = (pick: (d: CompanionDay) => number, list = present) => list.reduce((n, d) => n + pick(d), 0);

  const totalMs = sum((d) => d.focusMs);
  const prevDays = prev.filter((d): d is CompanionDay => d !== undefined);
  const prevTotalMs = sum((d) => d.focusMs, prevDays);
  const changePct = prevTotalMs > 0 ? Math.round(((totalMs - prevTotalMs) / prevTotalMs) * 100) : null;
  const activeDays = days.filter((d) => d.focusMs > 0).length;
  const best = days.reduce<WeekReview["best"]>((b, d) => (d.focusMs > (b?.focusMs ?? 0) ? d : b), null);
  const breaks = sum((d) => d.breaks);
  const lateNights = present.filter((d) => d.lateMs > LATE_NIGHT_MS).length;
  const distractingMs = sum((d) => d.distractingMs);

  const apps = new Map<string, number>();
  for (const d of present) {
    for (const [app, ms] of Object.entries(d.apps)) apps.set(appName(app), (apps.get(appName(app)) ?? 0) + ms);
  }
  const topApps = [...apps.entries()]
    .filter(([name]) => name !== "Other")
    .sort((a, b) => b[1] - a[1])
    .slice(0, 4);

  const hours = totalMs / 3_600_000;
  const tip: Tip =
    totalMs === 0
      ? "start"
      : lateNights >= 3
        ? "late"
        : hours >= 5 && breaks / hours < 0.5
          ? "breaks"
          : distractingMs > totalMs * 0.2
            ? "distracting"
            : changePct !== null && changePct >= 10
              ? "up"
              : changePct !== null && changePct <= -20
                ? "down"
                : "steady";

  return {
    days,
    totalMs,
    prevTotalMs,
    changePct,
    activeDays,
    avgMs: activeDays ? Math.round(totalMs / activeDays) : 0,
    best: best && best.focusMs > 0 ? best : null,
    sessions: sum((d) => d.focusSessions),
    breaks,
    agentTasks: sum((d) => d.agentTasks),
    lateNights,
    distractingMs,
    topApps,
    tip,
  };
}
