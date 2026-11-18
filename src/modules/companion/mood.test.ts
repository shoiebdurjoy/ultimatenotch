import { describe, expect, it } from "vitest";
import type { AgentSession, AgentState } from "../../ipc/agents";
import { DONE_GLOW_MS, moodOf, msUntilMoodChange } from "./mood";

const NOW = new Date(2026, 10, 18, 14, 0).getTime();

function session(state: AgentState, since = NOW): AgentSession {
  return { id: state + since, agent: "claude", project: "p", state, tool: null, target: null, since, request: null, canFocus: false, recent: [], created: since, context: null };
}

const quiet = { playing: false, agents: [] as AgentSession[], now: NOW };

describe("moodOf", () => {
  it("is chill when nothing happens", () => {
    expect(moodOf(quiet)).toBe("chill");
  });

  it("listens along when music plays", () => {
    expect(moodOf({ ...quiet, playing: true })).toBe("music");
  });

  it("shows an agent at work over the music", () => {
    expect(moodOf({ ...quiet, playing: true, agents: [session("working")] })).toBe("working");
  });

  it("asks for attention when an agent waits, above everything", () => {
    expect(moodOf({ ...quiet, playing: true, agents: [session("working"), session("question")] })).toBe("attention");
    expect(moodOf({ ...quiet, agents: [session("waiting")] })).toBe("attention");
  });

  it("is pleased for a while after an agent finished, then calms down", () => {
    const done = session("done", NOW - 1000);
    expect(moodOf({ ...quiet, agents: [done] })).toBe("done");
    expect(moodOf({ ...quiet, agents: [done], now: NOW - 1000 + DONE_GLOW_MS })).toBe("chill");
  });

  it("gets sleepy late at night, but music still wins", () => {
    const late = new Date(2026, 10, 18, 23, 30).getTime();
    const early = new Date(2026, 10, 18, 5, 59).getTime();
    expect(moodOf({ ...quiet, now: late })).toBe("sleepy");
    expect(moodOf({ ...quiet, now: early })).toBe("sleepy");
    expect(moodOf({ ...quiet, now: new Date(2026, 10, 18, 6, 0).getTime() })).toBe("chill");
    expect(moodOf({ ...quiet, now: late, playing: true })).toBe("music");
  });
});

describe("moodOf, focusing", () => {
  it("shows focus over music, but an agent still comes first", () => {
    expect(moodOf({ ...quiet, playing: true, focusing: true })).toBe("focus");
    expect(moodOf({ ...quiet, focusing: true, agents: [session("waiting")] })).toBe("attention");
  });
});

describe("msUntilMoodChange", () => {
  it("wakes when a finished agent's glow ends", () => {
    expect(msUntilMoodChange({ ...quiet, agents: [session("done", NOW - 1000)] })).toBe(DONE_GLOW_MS - 1000);
  });

  it("otherwise wakes at the next sleepy boundary", () => {
    expect(msUntilMoodChange(quiet)).toBe(9 * 3_600_000);
    expect(msUntilMoodChange({ ...quiet, now: new Date(2026, 10, 18, 23, 30).getTime() })).toBe(6.5 * 3_600_000);
  });
});
