import { describe, expect, it } from "vitest";
import { backgroundApps, fitSize, markOpened, recentApps, recordUse, sameApp, withPin } from "./Dock";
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

describe("pins by path", () => {
  it("tells a dropped program's path from an app name, and names it", async () => {
    const { isPath, stemOf } = await import("./Dock");
    expect(isPath(String.raw`C:\Tools\Antigravity.exe`)).toBe(true);
    expect(isPath("Google Chrome")).toBe(false);
    expect(stemOf(String.raw`C:\Users\me\Desktop\Spotify.lnk`)).toBe("Spotify");
  });
});

describe("fitSize", () => {
  it("keeps full-size icons while they fit, then shrinks, never below 26", () => {
    expect(fitSize(10)).toBe(40);
    expect(fitSize(24)).toBeLessThan(40);
    expect(fitSize(200)).toBe(26);
  });
});

describe("backgroundApps", () => {
  it("lists apps whose program runs without a window, not system helpers", () => {
    const list = [app("Slack"), app("Discord"), app("Settings")];
    const more = [...list, app("Steam"), app("Steam Support Center"), app("System Information"), app("Services")];
    const out = backgroundApps(more, ["slack", "discord", "svchost", "systemsettings", "steam", "system", "services"], ["discord"]);
    expect(out.map((a) => a.name)).toEqual(["Slack", "Steam"]);
  });
});

describe("sameApp", () => {
  it("matches exact words and aliases without confusing Photos with Photoshop", () => {
    expect(sameApp("Adobe Photoshop 2026", "photos")).toBe(false);
    expect(sameApp("Adobe Photoshop 2026", "photoshop")).toBe(true);
    expect(sameApp("Photos", "photos")).toBe(true);
    expect(sameApp("Google Chrome", "chrome")).toBe(true);
    expect(sameApp("Visual Studio Code", "code")).toBe(true);
    expect(sameApp("WordPad", "winword")).toBe(false);
    expect(sameApp("Microsoft Word", "winword")).toBe(true);
  });
});

describe("frecency learning", () => {
  it("learns frequently used apps and ranks them above one-off opens", () => {
    const now = 1_700_000_000_000;
    let usage = {};
    for (let i = 0; i < 6; i++) usage = recordUse(usage, "discord", now - 60_000 * (6 - i));
    for (let i = 0; i < 3; i++) usage = recordUse(usage, "spotify", now - 30_000 * (3 - i));
    usage = recordUse(usage, "notepad", now);
    const out = recentApps(apps, [], { notepad: now, steam: now - 10_000 }, [apps[0]], usage, now);
    expect(out.map((a) => a.name)).toEqual(["Discord", "Spotify", "Notepad"]);
  });
});
