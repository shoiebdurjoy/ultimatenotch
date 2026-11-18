import { useEffect, useState } from "react";
import type { AgentSession } from "../../ipc/agents";
import { useT } from "../../i18n";
import { moodOf, msUntilMoodChange, type Mood } from "./mood";
import "./companion.css";

/**
 * The companion: a small glowing orb. Its mood is a colour and a rhythm,
 * never a new shape. Only transform and opacity animate (compositor work),
 * and calm moods breathe a few times then rest still, so a resting island
 * costs no frames. Reduced motion keeps the colour and drops the motion.
 */
/** The companion's tab: a small orb with its glow ring. */
export function CompanionIcon({ size = 17 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <circle cx="12" cy="12" r="5" fill="currentColor" />
      <circle cx="12" cy="12" r="8.5" stroke="currentColor" strokeWidth="1.6" opacity="0.45" />
    </svg>
  );
}

/** The tools tab: a little toolbox. */
export function ToolsIcon({ size = 17 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M4 9h16v10a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 4 19V9Zm5 0V6.5A1.5 1.5 0 0 1 10.5 5h3A1.5 1.5 0 0 1 15 6.5V9M4 13.5h16" />
    </svg>
  );
}

/** "care": the companion speaking up for you (a break nudge). */
export type OrbMood = Mood | "care";

export function Orb({ mood, reduced }: { mood: OrbMood; reduced: boolean }) {
  const t = useT().companion.moods;
  return (
    // Keyed by mood: a new mood replays its entrance and its few breaths.
    <span key={mood} className={`orb orb--${mood}${reduced ? " orb--still" : ""}`} role="img" aria-label={t[mood]} title={t[mood]}>
      <span className="orb-glow" />
      <span className="orb-core" />
    </span>
  );
}

/**
 * The mood, re-read when time alone changes it (a glow ending, night falling).
 * Disabled, it schedules nothing and never re-renders the island.
 */
export function useMood(enabled: boolean, playing: boolean, agents: readonly AgentSession[], focusing = false): Mood {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!enabled) return;
    const wait = msUntilMoodChange({ playing, agents, now: Date.now() });
    // Timers longer than ~24.8 days overflow; the island re-renders long before.
    const timer = setTimeout(() => setNow(Date.now()), Math.min(wait + 50, 2 ** 31 - 1));
    return () => clearTimeout(timer);
  }, [enabled, playing, agents, now]);
  return moodOf({ playing, agents, now, focusing });
}
