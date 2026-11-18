import { describe, expect, it } from "vitest";
import { hasTodos, parseNote, toggleTodo } from "./note";

const NOTE = "Shopping\n[ ] milk\n- [x] bread\n  * [ ] call mom\nplain [ ] not a todo";

describe("note to-dos", () => {
  it("finds the to-do lines, done or not", () => {
    const lines = parseNote(NOTE);
    expect(lines.map((l) => [l.kind, l.done, l.text])).toEqual([
      ["text", false, "Shopping"],
      ["todo", false, "milk"],
      ["todo", true, "bread"],
      ["todo", false, "call mom"],
      ["text", false, "plain [ ] not a todo"],
    ]);
    expect(hasTodos(NOTE)).toBe(true);
    expect(hasTodos("just words")).toBe(false);
  });

  it("ticks and unticks one line, leaving the rest as written", () => {
    const once = toggleTodo(NOTE, 1);
    expect(once.split("\n")[1]).toBe("[x] milk");
    expect(toggleTodo(once, 1)).toBe(NOTE);
    expect(toggleTodo(NOTE, 2).split("\n")[2]).toBe("- [ ] bread");
    expect(toggleTodo(NOTE, 0)).toBe(NOTE);
  });
});
