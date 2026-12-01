/**
 * Live activities for the resting pill, like the iPhone's Dynamic Island:
 * what is running now (an export, a download, a meeting about to start),
 * most important first. Pure, so it is tested.
 */
import type { PcLive } from "../../ipc/pc";

export type LiveActivity =
  | { kind: "export"; key: string; app: string; minutes: number }
  | { kind: "download"; key: string; name: string; bps: number; count: number }
  | { kind: "meeting"; key: string; title: string; startsAt: number };

/** A meeting shows its countdown this long before it starts. */
export const MEETING_SOON_MS = 10 * 60_000;

export function liveActivities(live: PcLive | null, meetings: readonly { id: string; title: string; start: number; allDay?: boolean }[], now: number): LiveActivity[] {
  const out: LiveActivity[] = [];
  const next = meetings
    .filter((m) => !m.allDay && m.start > now && m.start - now <= MEETING_SOON_MS)
    .sort((a, b) => a.start - b.start)[0];
  if (next) out.push({ kind: "meeting", key: `meeting:${next.id}`, title: next.title, startsAt: next.start });
  for (const e of live?.exports ?? []) out.push({ kind: "export", key: `export:${e.app}`, app: e.app, minutes: e.minutes });
  const downloads = live?.downloads ?? [];
  if (downloads.length) {
    const fastest = [...downloads].sort((a, b) => b.bps - a.bps)[0];
    out.push({ kind: "download", key: "download", name: fastest.name, bps: downloads.reduce((n, d) => n + d.bps, 0), count: downloads.length });
  }
  return out;
}

/** Minutes and seconds left: "4:05". */
export function countdown(ms: number): string {
  const s = Math.max(0, Math.ceil(ms / 1000));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}
