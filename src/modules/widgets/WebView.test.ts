import { describe, expect, it } from "vitest";
import { chatSites, siteHost } from "./WebView";
import { obsAuth } from "../stream/obs";

describe("chatSites", () => {
  it("reads a channel or a link, and a video id or a link", () => {
    expect(chatSites("https://twitch.tv/some_one", "")[0].url).toBe("https://www.twitch.tv/popout/some_one/chat?darkpopout");
    expect(chatSites("", "https://www.youtube.com/watch?v=dQw4w9WgXcQ")[0].url).toContain("v=dQw4w9WgXcQ");
    expect(chatSites("", "https://youtu.be/dQw4w9WgXcQ")[0].url).toContain("v=dQw4w9WgXcQ");
    expect(chatSites(" ", "nope")).toEqual([]);
  });

  it("names a site by its host", () => {
    expect(siteHost("https://www.github.com/x")).toBe("github.com");
  });
});

describe("obsAuth", () => {
  it("answers in base64 of a SHA-256", async () => {
    const a = await obsAuth("pw", "salt", "challenge");
    expect(a).toHaveLength(44);
    expect(await obsAuth("pw", "salt", "challenge")).toBe(a);
    expect(await obsAuth("other", "salt", "challenge")).not.toBe(a);
  });
});
