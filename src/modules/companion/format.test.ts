import { describe, expect, it } from "vitest";
import { formatSpan } from "./format";

const MIN = 60_000;

describe("formatSpan", () => {
  it("says under a minute as zero minutes", () => {
    expect(formatSpan(20_000)).toBe("0 min");
  });

  it("counts whole minutes", () => {
    expect(formatSpan(42 * MIN + 59_000)).toBe("42 min");
  });

  it("adds hours past sixty minutes", () => {
    expect(formatSpan(60 * MIN)).toBe("1 h");
    expect(formatSpan(192 * MIN)).toBe("3 h 12");
  });
});
