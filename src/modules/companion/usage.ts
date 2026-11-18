/**
 * AI usage limits getting close: which deserve a word, said once per level
 * (80%, then 95%) and per limit window (a reset starts over).
 */
import type { AgentUsage } from "../../ipc/agents";

export interface UsageAlert {
  /** Unique per agent, window, reset and level: said once. */
  key: string;
  agent: string;
  /** 300: five hours; 10080: a week. */
  minutes: number;
  used: number;
  level: 80 | 95;
  /** Seconds since 1970. */
  resetsAt: number | null;
  /** At the current pace, minutes until it is full. */
  fullIn: number | null;
}

const LEVELS = [95, 80] as const;
/** Figures older than this are not trusted (the agent has not run for a while). */
const STALE_MS = 2 * 3_600_000;

export function usageAlerts(all: readonly AgentUsage[], said: ReadonlySet<string>, now = Date.now()): UsageAlert[] {
  const out: UsageAlert[] = [];
  for (const u of all) {
    if (now - u.updated > STALE_MS) continue;
    for (const w of u.windows) {
      const level = LEVELS.find((l) => w.used >= l);
      if (!level) continue;
      const key = `${u.agent}:${w.minutes}:${w.resetsAt ?? 0}:${level}`;
      if (said.has(key)) continue;
      out.push({ key, agent: u.agent, minutes: w.minutes, used: w.used, level, resetsAt: w.resetsAt, fullIn: w.fullIn ?? null });
    }
  }
  return out.sort((a, b) => b.used - a.used);
}
