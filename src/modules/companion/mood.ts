/**
 * The companion's mood: a pure function of what the island already knows
 * (music, agents, the hour). No polling of its own: the island re-renders
 * when those change, and `msUntilMoodChange` says when time alone will.
 */
import type { AgentSession } from "../../ipc/agents";

export type Mood = "chill" | "focus" | "music" | "working" | "attention" | "done" | "sleepy";

/** After an agent finishes, the companion stays pleased this long. */
export const DONE_GLOW_MS = 3 * 60_000;
/** Late at night: from this hour… */
const SLEEPY_FROM = 23;
/** …until this one. */
const SLEEPY_UNTIL = 6;

export interface MoodInput {
  playing: boolean;
  agents: readonly AgentSession[];
  now: number;
  /** A focus session runs. */
  focusing?: boolean;
}

const waiting = (s: AgentSession) => s.state === "waiting" || s.state === "question";
const justDone = (s: AgentSession, now: number) => s.state === "done" && now - s.since < DONE_GLOW_MS;

function sleepyAt(now: number): boolean {
  const hour = new Date(now).getHours();
  return hour >= SLEEPY_FROM || hour < SLEEPY_UNTIL;
}

/** Most urgent first: an agent waiting, one at work, deep focus, music, a finished one, the hour. */
export function moodOf({ playing, agents, now, focusing = false }: MoodInput): Mood {
  if (agents.some(waiting)) return "attention";
  if (agents.some((s) => s.state === "working")) return "working";
  if (focusing) return "focus";
  if (playing) return "music";
  if (agents.some((s) => justDone(s, now))) return "done";
  if (sleepyAt(now)) return "sleepy";
  return "chill";
}

/** How long until the mood may change with no event: a glow ending, or the night starting or ending. */
export function msUntilMoodChange({ agents, now }: MoodInput): number {
  const glows = agents.filter((s) => justDone(s, now)).map((s) => s.since + DONE_GLOW_MS - now);
  const next = new Date(now);
  next.setMinutes(0, 0, 0);
  next.setHours(sleepyAt(now) ? SLEEPY_UNTIL : SLEEPY_FROM);
  if (next.getTime() <= now) next.setDate(next.getDate() + 1);
  return Math.min(next.getTime() - now, ...glows);
}
