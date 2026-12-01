import { describe, expect, it } from "vitest";
import { countdown, liveActivities } from "./activities";
import type { PcLive } from "../../ipc/pc";

const live = (over: Partial<PcLive> = {}): PcLive => ({ downBps: 0, upBps: 0, gpu: null, pingMs: null, downloads: [], exports: [], camera: false, mic: false, ...over });

describe("liveActivities", () => {
  it("is empty when nothing runs", () => {
    expect(liveActivities(live(), [], 0)).toEqual([]);
    expect(liveActivities(null, [], 0)).toEqual([]);
  });

  it("puts a meeting about to start first, then exports, then downloads", () => {
    const now = 1_000_000;
    const a = liveActivities(
      live({ exports: [{ app: "Premiere Pro", minutes: 3 }], downloads: [{ name: "a.zip", bytes: 1, bps: 100 }, { name: "b.iso", bytes: 1, bps: 900 }] }),
      [{ id: "m", title: "Standup", start: now + 5 * 60_000 }, { id: "late", title: "Later", start: now + 60 * 60_000 }],
      now,
    );
    expect(a.map((x) => x.kind)).toEqual(["meeting", "export", "download"]);
    const d = a[2];
    expect(d.kind === "download" && d.name).toBe("b.iso");
    expect(d.kind === "download" && d.bps).toBe(1000);
    expect(d.kind === "download" && d.count).toBe(2);
  });

  it("skips all-day and past meetings", () => {
    expect(liveActivities(null, [{ id: "x", title: "Holiday", start: 10, allDay: true }, { id: "y", title: "Done", start: -5 }], 0)).toEqual([]);
  });
});

describe("countdown", () => {
  it("shows minutes and seconds", () => {
    expect(countdown(245_000)).toBe("4:05");
    expect(countdown(-1)).toBe("0:00");
  });
});
