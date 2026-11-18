import { describe, expect, it } from "vitest";
import type { AgentUsage } from "../../ipc/agents";
import { usageAlerts } from "./usage";

const NOW = 1_800_000_000_000;

function usage(agent: string, used: number, minutes = 300, resetsAt = 1_800_010_000): AgentUsage {
  return { agent, windows: [{ minutes, used, resetsAt }], updated: NOW };
}

describe("usageAlerts", () => {
  it("says nothing under 80%", () => {
    expect(usageAlerts([usage("claude", 79)], new Set(), NOW)).toEqual([]);
  });

  it("warns at 80% and again at 95%, the closest first", () => {
    const alerts = usageAlerts([usage("claude", 82), usage("codex", 96, 10080)], new Set(), NOW);
    expect(alerts.map((a) => [a.agent, a.level])).toEqual([
      ["codex", 95],
      ["claude", 80],
    ]);
  });

  it("does not repeat a level already said for the same window", () => {
    const said = new Set(usageAlerts([usage("claude", 85)], new Set(), NOW).map((a) => a.key));
    expect(usageAlerts([usage("claude", 88)], said, NOW)).toEqual([]);
    expect(usageAlerts([usage("claude", 97)], said, NOW)[0].level).toBe(95);
    // A new window (it reset): said again.
    expect(usageAlerts([usage("claude", 85, 300, 1_800_030_000)], said, NOW)).toHaveLength(1);
  });

  it("ignores figures too old to trust", () => {
    expect(usageAlerts([{ ...usage("claude", 99), updated: NOW - 3 * 3_600_000 }], new Set(), NOW)).toEqual([]);
  });
});
