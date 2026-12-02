import { describe, expect, it } from "vitest";
import { markOpened, recentApps, withPin } from "./Dock";
import { monthCells } from "../desk/DeskWidget";

const app = (name: string) => ({ key: name.toLowerCase(), name, icon: "" });
const apps = [app("Google Chrome"), app("Spotify"), app("Notepad"), app("Discord"), app("Steam")];

describe("recentApps", () => {
  it("leaves out pinned apps, keeps open ones, latest first, three at most", () => {
    const seen = { notepad: 5, spotify: 9, discord: 7, steam: 6, chrome: 10 };
    const out = recentApps(apps, [], seen, [apps[0]]);
    expect(out.map((a) => a.name)).toEqual(["Spotify", "Discord", "Steam"]);
  });

  it("puts apps opened from the launcher first, once", () => {
    const out = recentApps(apps, [apps[2]], { notepad: 1, spotify: 2 }, []);
    expect(out.map((a) => a.name)).toEqual(["Notepad", "Spotify"]);
  });

  it("skips programs with no app to start", () => {
    expect(recentApps(apps, [], { "unknown-tool": 3 }, [])).toEqual([]);
  });
});

describe("markOpened", () => {
  it("stamps only programs that just appeared, so the order stays put", () => {
    const out = markOpened({ spotify: 1, notepad: 2 }, ["spotify"], ["spotify", "steam"], 9);
    expect(out).toEqual({ steam: 9, notepad: 2, spotify: 1 });
  });
});

describe("withPin", () => {
  it("adds once at the end and removes regardless of case", () => {
    expect(withPin(["Chrome", "Spotify"], "spotify", true)).toEqual(["Chrome", "spotify"]);
    expect(withPin(["Chrome", "Spotify"], "spotify", false)).toEqual(["Chrome"]);
  });
});

describe("monthCells", () => {
  it("starts on Monday with blanks before the 1st", () => {
    // December 2026 starts on a Tuesday.
    const cells = monthCells(2026, 11);
    expect(cells[0]).toBe(0);
    expect(cells[1]).toBe(1);
    expect(cells.filter((d) => d > 0)).toHaveLength(31);
  });
});
