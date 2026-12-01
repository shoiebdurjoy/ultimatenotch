import { describe, expect, it } from "vitest";
import { loadTone } from "./GameStrip";

describe("loadTone", () => {
  it("reads calm, busy and hot", () => {
    expect(loadTone(null)).toBe("calm");
    expect(loadTone(40)).toBe("calm");
    expect(loadTone(80)).toBe("busy");
    expect(loadTone(95)).toBe("hot");
    expect(loadTone(80, 78, 86)).toBe("busy");
  });
});
