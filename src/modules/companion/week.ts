/**
 * The week in review, from the companion's history: focus per day, the
 * best day, the change from the week before, breaks, sessions, agent tasks,
 * late nights, distractions, the apps that had your time, and one tip.
 */
import type { CompanionDay } from "../../ipc/companion";

export type Tip = "start" | "late" | "breaks" | "distracting" | "up" | "down" | "steady";

export type AppCategory = "dev" | "ai" | "web" | "creative" | "comms" | "other";

export interface DayDetail {
  date: string;
  focusMs: number;
  distractingMs: number;
  lateMs: number;
  sessions: number;
  breaks: number;
  agentTasks: number;
  firstActive: number | null;
  lastActive: number | null;
  apps: [string, number][];
  hours: number[];
  distractHours: number[];
}

export interface AppTrend {
  name: string;
  ms: number;
  pct: number;
  category: AppCategory;
  changePct: number | null;
}

export interface CategorySlice {
  id: AppCategory;
  label: string;
  ms: number;
  pct: number;
}

export interface HeatmapCell {
  date: string;
  focusMs: number;
  level: 0 | 1 | 2 | 3 | 4;
}

export interface WeekReview {
  /** The 7 days of the selected week, oldest first; a day without history is zero. */
  days: DayDetail[];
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
  lateMs: number;
  distractingMs: number;
  /** 0–100 deep work ratio: focus / (focus + distracting). */
  deepWorkPct: number;
  /** 0–100 composite weekly Focus Score. */
  focusScore: number;
  /** Current consecutive active-day streak across history. */
  currentStreak: number;
  /** Best consecutive active-day streak across stored history. */
  bestStreak: number;
  /** Aggregated 24-hour active and distracting minutes for this week. */
  hours: number[];
  distractHours: number[];
  /** Best 2-hour contiguous focus window start hour (0–23), or null. */
  peakHour: number | null;
  /** Peak distraction hour (0–23), or null. */
  driftHour: number | null;
  /** Average start-of-day and end-of-day minutes after midnight. */
  avgStartMin: number | null;
  avgEndMin: number | null;
  /** [app, ms], the biggest first. */
  topApps: [string, number][];
  /** Rich per-app breakdown with category and week-over-week delta. */
  appTrends: AppTrend[];
  /** Auto-categorized time slices. */
  categories: CategorySlice[];
  tip: Tip;
}

const LATE_NIGHT_MS = 15 * 60_000;
export const DEFAULT_GOAL_HOURS = 4;

const APP_NAMES: Record<string, string> = {
  code: "VS Code",
  chrome: "Chrome",
  msedge: "Edge",
  firefox: "Firefox",
  brave: "Brave",
  windowsterminal: "Terminal",
  mintty: "Git Bash",
  explorer: "Explorer",
  antigravity: "Antigravity",
  cursor: "Cursor",
  slack: "Slack",
  discord: "Discord",
  teams: "Teams",
  "ms-teams": "Teams",
  whatsapp: "WhatsApp",
  "whatsapp.root": "WhatsApp",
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
  qbittorrent: "qBittorrent",
  other: "Other",
};

const CATEGORY_LABELS: Record<AppCategory, string> = {
  dev: "Dev",
  ai: "AI",
  web: "Web",
  creative: "Creative",
  comms: "Comms",
  other: "Other",
};

export function categorizeApp(name: string): AppCategory {
  const n = name.toLowerCase();
  if (/antigravity|claude|codex|chatgpt|perplexity|copilot/.test(n)) return "ai";
  if (/vs code|code|cursor|terminal|git bash|mintty|powershell|cmd|docker|intellij|pycharm|webstorm|rider|sublime|neovim|vim|zed/.test(n)) return "dev";
  if (/chrome|edge|firefox|brave|arc|opera|vivaldi/.test(n)) return "web";
  if (/photoshop|premiere|after effects|resolve|illustrator|blender|figma|media encoder|audition|lightroom|canva/.test(n)) return "creative";
  if (/discord|slack|teams|whatsapp|telegram|outlook|spotify|vlc|messenger|zoom/.test(n)) return "comms";
  return "other";
}

/** A program's name as people say it: "Code" → "VS Code". */
export function appName(exe: string): string {
  return APP_NAMES[exe.toLowerCase()] ?? exe;
}

/** "YYYY-MM-DD" in local time. */
export function dateKey(date: Date): string {
  const p = (n: number) => String(n).padStart(2, "0");
  return `${date.getFullYear()}-${p(date.getMonth() + 1)}-${p(date.getDate())}`;
}

/** Formats minutes after midnight as "9:30 AM" / "11:45 PM". */
export function formatMinuteOfDay(min: number | null): string {
  if (min === null) return "–";
  const m = ((Math.round(min) % 1440) + 1440) % 1440;
  const h24 = Math.floor(m / 60);
  const mm = String(m % 60).padStart(2, "0");
  const suffix = h24 >= 12 ? "PM" : "AM";
  const h12 = h24 % 12 || 12;
  return `${h12}:${mm} ${suffix}`;
}

/** `count` calendar days ending `offset` days before `today`, oldest first. */
function lastDays(today: Date, count: number, offset = 0): string[] {
  return Array.from({ length: count }, (_, i) => {
    const d = new Date(today);
    d.setDate(d.getDate() - (count - 1 - i + offset));
    return dateKey(d);
  });
}

function mergeApps(list: readonly CompanionDay[]): Map<string, number> {
  const map = new Map<string, number>();
  for (const d of list) {
    for (const [app, ms] of Object.entries(d.apps)) {
      const label = appName(app);
      if (label === "Other") continue;
      map.set(label, (map.get(label) ?? 0) + ms);
    }
  }
  return map;
}

function streaks(history: readonly CompanionDay[], today: Date): { current: number; best: number } {
  const active = new Set(history.filter((d) => d.focusMs > 0).map((d) => d.date));
  const dates = lastDays(today, 60);
  let best = 0;
  let run = 0;
  for (const date of dates) {
    if (active.has(date)) {
      run += 1;
      if (run > best) best = run;
    } else {
      run = 0;
    }
  }
  // Current streak: count backwards from today (allow today to be 0 if yesterday was active).
  let current = 0;
  let idx = dates.length - 1;
  if (idx >= 0 && !active.has(dates[idx])) idx -= 1;
  while (idx >= 0 && active.has(dates[idx])) {
    current += 1;
    idx -= 1;
  }
  return { current, best };
}

function computeFocusScore(
  totalMs: number,
  distractingMs: number,
  activeDays: number,
  daysHitGoal: number,
  breaks: number,
  lateNights: number,
): number {
  if (totalMs === 0) return 0;
  const deepRatio = totalMs / Math.max(1, totalMs + distractingMs);
  const deepPts = deepRatio * 42;
  const goalPts = (daysHitGoal / Math.max(1, activeDays)) * 28;
  const hrs = totalMs / 3_600_000;
  const bph = hrs > 0 ? breaks / hrs : 0;
  // Sweet spot ~0.7–2.5 breaks/hour; gentle ramp.
  const breakPts = Math.min(1, bph / 0.8) * 15;
  const sleepPts = Math.max(0, 15 - lateNights * 3.5);
  return Math.max(1, Math.min(100, Math.round(deepPts + goalPts + breakPts + sleepPts)));
}

export function heatmapDays(history: readonly CompanionDay[], today = new Date(), count = 56, goalMs = DEFAULT_GOAL_HOURS * 3_600_000): HeatmapCell[] {
  const byDate = new Map(history.map((d) => [d.date, d.focusMs]));
  const dates = lastDays(today, count);
  const scale = Math.max(goalMs, ...dates.map((d) => byDate.get(d) ?? 0), 3_600_000);
  return dates.map((date) => {
    const focusMs = byDate.get(date) ?? 0;
    const ratio = focusMs / scale;
    const level: 0 | 1 | 2 | 3 | 4 = focusMs === 0 ? 0 : ratio < 0.25 ? 1 : ratio < 0.55 ? 2 : ratio < 0.85 ? 3 : 4;
    return { date, focusMs, level };
  });
}

export function weekReview(
  history: readonly CompanionDay[],
  today = new Date(),
  weekOffset = 0,
  goalMs = DEFAULT_GOAL_HOURS * 3_600_000,
): WeekReview {
  const byDate = new Map(history.map((d) => [d.date, d]));
  const dayOffset = Math.max(0, weekOffset) * 7;
  const dates = lastDays(today, 7, dayOffset);
  const week = dates.map((date) => byDate.get(date));
  const prev = lastDays(today, 7, dayOffset + 7).map((date) => byDate.get(date));
  const days: DayDetail[] = dates.map((date, i) => {
    const d = week[i];
    const appEntries = d
      ? [...mergeApps([d]).entries()].sort((a, b) => b[1] - a[1]).slice(0, 6)
      : [];
    return {
      date,
      focusMs: d?.focusMs ?? 0,
      distractingMs: d?.distractingMs ?? 0,
      lateMs: d?.lateMs ?? 0,
      sessions: d?.focusSessions ?? 0,
      breaks: d?.breaks ?? 0,
      agentTasks: d?.agentTasks ?? 0,
      firstActive: d?.firstActive ?? null,
      lastActive: d?.lastActive ?? null,
      apps: appEntries,
      hours: Array.from({ length: 24 }, (_, h) => d?.hours?.[h] ?? 0),
      distractHours: Array.from({ length: 24 }, (_, h) => d?.distractHours?.[h] ?? 0),
    };
  });
  const present = week.filter((d): d is CompanionDay => d !== undefined);
  const sum = (pick: (d: CompanionDay) => number, list = present) => list.reduce((n, d) => n + pick(d), 0);

  const totalMs = sum((d) => d.focusMs);
  const prevDays = prev.filter((d): d is CompanionDay => d !== undefined);
  const prevTotalMs = sum((d) => d.focusMs, prevDays);
  const changePct = prevTotalMs > 0 ? Math.round(((totalMs - prevTotalMs) / prevTotalMs) * 100) : null;
  const activeDays = days.filter((d) => d.focusMs > 0).length;
  const best = days.reduce<WeekReview["best"]>((b, d) => (d.focusMs > (b?.focusMs ?? 0) ? { date: d.date, focusMs: d.focusMs } : b), null);
  const breaks = sum((d) => d.breaks);
  const lateNights = present.filter((d) => d.lateMs > LATE_NIGHT_MS).length;
  const lateMs = sum((d) => d.lateMs);
  const distractingMs = sum((d) => d.distractingMs);
  const deepWorkPct = totalMs + distractingMs > 0 ? Math.round((totalMs / (totalMs + distractingMs)) * 100) : 100;
  const daysHitGoal = days.filter((d) => d.focusMs >= goalMs).length;
  const focusScore = computeFocusScore(totalMs, distractingMs, activeDays, daysHitGoal, breaks, lateNights);
  const { current: currentStreak, best: bestStreak } = streaks(history, today);

  // 24-hour rhythm aggregation.
  const hours = Array.from({ length: 24 }, (_, h) => days.reduce((n, d) => n + (d.hours[h] ?? 0), 0));
  const distractHours = Array.from({ length: 24 }, (_, h) => days.reduce((n, d) => n + (d.distractHours[h] ?? 0), 0));
  let peakHour: number | null = null;
  let peakSum = 0;
  for (let h = 0; h < 23; h++) {
    const pair = hours[h] + hours[h + 1];
    if (pair > peakSum) {
      peakSum = pair;
      peakHour = h;
    }
  }
  let driftHour: number | null = null;
  let driftMax = 0;
  for (let h = 0; h < 24; h++) {
    if (distractHours[h] > driftMax) {
      driftMax = distractHours[h];
      driftHour = h;
    }
  }
  const starts = present.map((d) => d.firstActive).filter((v): v is number => v !== null && v !== undefined);
  const ends = present.map((d) => d.lastActive).filter((v): v is number => v !== null && v !== undefined);
  const avgStartMin = starts.length ? Math.round(starts.reduce((a, b) => a + b, 0) / starts.length) : null;
  const avgEndMin = ends.length ? Math.round(ends.reduce((a, b) => a + b, 0) / ends.length) : null;

  const apps = mergeApps(present);
  const prevApps = mergeApps(prevDays);
  const appTotal = [...apps.values()].reduce((a, b) => a + b, 0);
  const sortedApps = [...apps.entries()].sort((a, b) => b[1] - a[1]);
  const topApps = sortedApps.slice(0, 4);
  const appTrends: AppTrend[] = sortedApps.slice(0, 8).map(([name, ms]) => {
    const prevMs = prevApps.get(name) ?? 0;
    return {
      name,
      ms,
      pct: appTotal > 0 ? Math.round((ms / appTotal) * 100) : 0,
      category: categorizeApp(name),
      changePct: prevMs > 60_000 ? Math.round(((ms - prevMs) / prevMs) * 100) : null,
    };
  });

  const catMap = new Map<AppCategory, number>();
  for (const [name, ms] of sortedApps) {
    const cat = categorizeApp(name);
    catMap.set(cat, (catMap.get(cat) ?? 0) + ms);
  }
  const categories: CategorySlice[] = [...catMap.entries()]
    .sort((a, b) => b[1] - a[1])
    .map(([id, ms]) => ({
      id,
      label: CATEGORY_LABELS[id],
      ms,
      pct: appTotal > 0 ? Math.round((ms / appTotal) * 100) : 0,
    }));

  const hourTotal = totalMs / 3_600_000;
  const tip: Tip =
    totalMs === 0
      ? "start"
      : lateNights >= 3
        ? "late"
        : hourTotal >= 5 && breaks / hourTotal < 0.5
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
    lateMs,
    distractingMs,
    deepWorkPct,
    focusScore,
    currentStreak,
    bestStreak,
    hours,
    distractHours,
    peakHour,
    driftHour,
    avgStartMin,
    avgEndMin,
    topApps,
    appTrends,
    categories,
    tip,
  };
}

/** Clean Markdown summary ready to paste into notes, journals, or standups. */
export function formatWeekMarkdown(review: WeekReview, fmt: (ms: number) => string): string {
  const first = review.days[0]?.date ?? "";
  const last = review.days[review.days.length - 1]?.date ?? "";
  const delta = review.changePct !== null ? ` (${review.changePct >= 0 ? "+" : ""}${review.changePct}% vs prev week)` : "";
  const lines = [
    `## Focus Week (${first} → ${last})`,
    `- **Focus:** ${fmt(review.totalMs)}${delta} · **Avg:** ${fmt(review.avgMs)}/day · **Score:** ${review.focusScore}/100`,
    `- **Deep Work:** ${review.deepWorkPct}% · **Streak:** ${review.currentStreak}d (best ${review.bestStreak}d) · **AI Tasks:** ${review.agentTasks}`,
    `- **Sessions / Breaks:** ${review.sessions} / ${review.breaks}${review.lateNights > 0 ? ` · **Late nights:** ${review.lateNights}` : ""}`,
  ];
  if (review.peakHour !== null) {
    lines.push(`- **Peak window:** ${String(review.peakHour).padStart(2, "0")}:00–${String((review.peakHour + 2) % 24).padStart(2, "0")}:00`);
  }
  if (review.appTrends.length > 0) {
    lines.push(`- **Top apps:** ${review.appTrends.slice(0, 5).map((a) => `${a.name} (${fmt(a.ms)}, ${a.pct}%)`).join(" · ")}`);
  }
  return lines.join("\n");
}
