import { describe, expect, it } from "vitest";
import { orderTabs, tabShown, TABS } from "./tabs";

const def = (id: string) => TABS.find((t) => t.id === id)!;
const ids = (order: string[]) => orderTabs(order).map((t) => t.id);

describe("orderTabs", () => {
  it("keeps the default order when the settings give none", () => {
    expect(ids([])).toEqual(["home", "hub", "downloads", "timer", "calendar", "agents", "controls", "mirror", "notifications", "shelf", "clipboard", "companion", "tools", "widgets", "web"]);
  });

  it("follows the settings, the tabs they omit after, home always first", () => {
    expect(ids(["clipboard", "home", "controls"])).toEqual(["home", "clipboard", "controls", "hub", "downloads", "timer", "calendar", "agents", "mirror", "notifications", "shelf", "companion", "tools", "widgets", "web"]);
  });

  it("ignores ids it does not know (a removed plugin)", () => {
    expect(ids(["plugin:gone", "shelf"])[1]).toBe("shelf");
  });
});

describe("tabShown", () => {
  it("shows every enabled tab even when empty, and respects content-only rules", () => {
    expect(tabShown(def("controls"), "home", 0, [])).toBe(true);
    expect(tabShown(def("timer"), "home", 0, [])).toBe(true);
    expect(tabShown(def("clipboard"), "home", 0, [])).toBe(true);
    expect(tabShown(def("shelf"), "home", 0, [])).toBe(true);
    expect(tabShown({ id: "shelf", when: "content", hideable: true }, "home", 0, [])).toBe(false);
    expect(tabShown({ id: "shelf", when: "content", hideable: true }, "home", 2, [])).toBe(true);
  });

  it("leaves out hidden tabs, but never home nor the one on screen", () => {
    expect(tabShown(def("timer"), "home", 0, ["timer"])).toBe(false);
    expect(tabShown(def("clipboard"), "home", 3, ["clipboard"])).toBe(false);
    expect(tabShown(def("home"), "timer", 0, ["home"])).toBe(true);
    expect(tabShown(def("timer"), "timer", 0, ["timer"])).toBe(true);
  });
});
