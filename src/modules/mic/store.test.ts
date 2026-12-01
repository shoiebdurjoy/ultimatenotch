import { describe, expect, it } from "vitest";
import { callLength } from "./store";

describe("callLength", () => {
  it("shows minutes and seconds, hours when needed", () => {
    expect(callLength(0)).toBe("0:00");
    expect(callLength(247_000)).toBe("4:07");
    expect(callLength(3_729_000)).toBe("1:02:09");
    expect(callLength(-5)).toBe("0:00");
  });
});
