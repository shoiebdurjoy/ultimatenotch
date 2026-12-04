import { describe, expect, it } from "vitest";
import type { CompanionDay } from "../../ipc/companion";
import { appName, categorizeApp, formatMinuteOfDay, formatWeekMarkdown, heatmapDays, weekReview } from "./week";

const H = 3_600_000;

function day(date: string, focusH: number, extra: Partial<CompanionDay> = {}): CompanionDay {
  return { date, focusMs: focusH * H, breaks: 4, focusSessions: 2, agentTasks: 1, firstActive: 540, lastActive: 1080, lateMs: 0, distractingMs: 0, apps: { Code: focusH * H * 0.7, chrome: focusH * H * 0.3 }, ...extra };
}

const TODAY = new Date(2026, 10, 22); // a Sunday

describe("weekReview", () => {
  it("lays out the last seven days, oldest first, empty days included", () => {
    const r = weekReview([day("2026-11-16", 4), day("2026-11-18", 6), day("2026-11-22", 2)], TODAY);
    expect(r.days.map((d) => d.date)).toEqual(["2026-11-16", "2026-11-17", "2026-11-18", "2026-11-19", "2026-11-20", "2026-11-21", "2026-11-22"]);
    expect(r.days.map((d) => d.focusMs / H)).toEqual([4, 0, 6, 0, 0, 0, 2]);
    expect(r.totalMs).toBe(12 * H);
    expect(r.activeDays).toBe(3);
    expect(r.avgMs).toBe(4 * H);
    expect(r.best?.date).toBe("2026-11-18");
  });

  it("compares with the week before", () => {
    const r = weekReview([day("2026-11-10", 10), day("2026-11-18", 12)], TODAY);
    expect(r.prevTotalMs).toBe(10 * H);
    expect(r.changePct).toBe(20);
    expect(weekReview([day("2026-11-18", 12)], TODAY).changePct).toBeNull();
  });

  it("adds up apps and names them kindly", () => {
    const r = weekReview([day("2026-11-17", 10), day("2026-11-18", 10)], TODAY);
    expect(r.topApps[0]).toEqual(["VS Code", 14 * H]);
    expect(appName("Code")).toBe("VS Code");
    expect(appName("msedge")).toBe("Edge");
    expect(appName("SomethingElse")).toBe("SomethingElse");
  });

  it("gives one honest tip, the most useful first", () => {
    const late = [16, 17, 18].map((d) => day(`2026-11-${d}`, 6, { lateMs: H }));
    expect(weekReview(late, TODAY).tip).toBe("late");
    expect(weekReview([day("2026-11-17", 12, { breaks: 1 })], TODAY).tip).toBe("breaks");
    expect(weekReview([day("2026-11-17", 6, { distractingMs: 3 * H })], TODAY).tip).toBe("distracting");
    expect(weekReview([day("2026-11-10", 5), day("2026-11-17", 8)], TODAY).tip).toBe("up");
    expect(weekReview([], TODAY).tip).toBe("start");
  });

  it("computes Focus Score, streaks, categories, 24h rhythm, multi-week offset, and 56-day heatmap", () => {
    const hrs = Array(24).fill(0);
    hrs[21] = 45;
    hrs[22] = 50;
    const dhrs = Array(24).fill(0);
    dhrs[16] = 20;
    const hist = [
      day("2026-11-12", 5, { apps: { antigravity: 4 * H, chrome: H } }),
      day("2026-11-20", 4, { hours: hrs, distractHours: dhrs, apps: { antigravity: 3 * H, Code: H } }),
      day("2026-11-21", 5, { hours: hrs, apps: { antigravity: 4 * H, chrome: H } }),
      day("2026-11-22", 6, { hours: hrs, apps: { claude: 4 * H, Code: 2 * H } }),
    ];
    const r = weekReview(hist, TODAY, 0, 4 * H);
    expect(r.focusScore).toBeGreaterThanOrEqual(80);
    expect(r.currentStreak).toBe(3);
    expect(r.bestStreak).toBe(3);
    expect(r.peakHour).toBe(21);
    expect(r.driftHour).toBe(16);
    expect(r.avgStartMin).toBe(540);
    expect(formatMinuteOfDay(r.avgStartMin)).toBe("9:00 AM");
    expect(categorizeApp("Antigravity")).toBe("ai");
    expect(categorizeApp("VS Code")).toBe("dev");
    expect(r.categories[0].id).toBe("ai");
    // Multi-week navigation: weekOffset=1 sees 2026-11-12.
    const prev = weekReview(hist, TODAY, 1, 4 * H);
    expect(prev.totalMs).toBe(5 * H);
    // 56-day heatmap
    const cells = heatmapDays(hist, TODAY, 56, 4 * H);
    expect(cells).toHaveLength(56);
    expect(cells[cells.length - 1].level).toBe(4);
    // Markdown summary
    const md = formatWeekMarkdown(r, (ms) => `${Math.round(ms / H)}h`);
    expect(md).toContain("Focus Week");
    expect(md).toContain("Score:");
  });
});
