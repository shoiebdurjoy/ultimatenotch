import { describe, expect, it } from "vitest";
import type { CompanionDay } from "../../../ipc/companion";
import { MIN_DAYS, autoPersona, learn } from "./learn";

const days = (n: number) => Array.from({ length: n }, (_, i) => day(`2026-11-${String(i + 1).padStart(2, "0")}`));

const hours = (fill: (h: number) => number) => Array.from({ length: 24 }, (_, h) => fill(h));

function day(date: string, extra: Partial<CompanionDay> = {}): CompanionDay {
  return {
    date, focusMs: 5 * 3_600_000, breaks: 4, focusSessions: 2, agentTasks: 1, firstActive: 9 * 60 + 10, lastActive: 18 * 60, lateMs: 0, distractingMs: 0, apps: {},
    hours: hours((h) => (h >= 10 && h < 12 ? 55 : h >= 9 && h < 18 ? 30 : 0)),
    distractHours: hours((h) => (h === 15 ? 25 : 0)),
    nudgesDone: 3, nudgesSnoozed: 1,
    ...extra,
  };
}

describe("learn", () => {
  it("needs a few days before saying anything", () => {
    expect(learn([day("2026-11-18")]).days).toBe(1);
    expect(learn([day("2026-11-18")]).peakStart).toBeNull();
    expect(learn(days(MIN_DAYS - 1)).peakStart).toBeNull();
  });

  it("finds the best two focus hours, the weak hour and the usual start", () => {
    const l = learn(days(MIN_DAYS));
    expect(l.days).toBe(15);
    expect(l.peakStart).toBe(10);
    expect(l.distractHour).toBe(15);
    expect(l.usualStart).toBe(9);
    expect(l.acceptRate).toBeCloseTo(0.75);
  });

  it("ignores days recorded before learning existed", () => {
    const old = { ...day("2026-11-10"), hours: undefined, distractHours: undefined };
    expect(learn([old, old, old]).days).toBe(0);
  });

  it("turns strict at your weak hour, friendly at night, playful otherwise", () => {
    const l = learn(days(MIN_DAYS));
    expect(autoPersona(l, 15, false)).toBe("coach");
    expect(autoPersona(l, 23, false)).toBe("friend");
    expect(autoPersona(l, 13, true)).toBe("coach");
    expect(autoPersona(l, 13, false)).toBe("jester");
  });
});
