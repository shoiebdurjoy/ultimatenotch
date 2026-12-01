import { describe, expect, it } from "vitest";
import { reminderRequest } from "./remind";

const NOW = new Date(2026, 10, 19, 14, 0, 0).getTime();
const MIN = 60_000;

describe("reminderRequest", () => {
  it("is not one without the words", () => {
    expect(reminderRequest("call mom in 20 min", NOW)).toBeNull();
    expect(reminderRequest("remind me", NOW)).toBeNull();
    expect(reminderRequest("remind me to call mom", NOW)).toBeNull();
  });

  it("reads 'in <duration> to <what>'", () => {
    expect(reminderRequest("remind me in 20 min to call mom", NOW)).toEqual({ text: "call mom", at: NOW + 20 * MIN, repeat: "none" });
    expect(reminderRequest("Remind me in 1h30 to Stretch", NOW)).toEqual({ text: "Stretch", at: NOW + 90 * MIN, repeat: "none" });
  });

  it("reads '<what> in <duration>'", () => {
    expect(reminderRequest("remind me to drink water in 45 min", NOW)).toEqual({ text: "drink water", at: NOW + 45 * MIN, repeat: "none" });
  });

  it("reads French", () => {
    expect(reminderRequest("rappelle-moi dans 10 min de sortir le linge", NOW)).toEqual({ text: "sortir le linge", at: NOW + 10 * MIN, repeat: "none" });
    expect(reminderRequest("rappelle moi à 18h30 d'appeler Paul", NOW)?.text).toBe("appeler Paul");
  });

  it("reads a time of day, tomorrow when it has passed", () => {
    expect(reminderRequest("remind me at 16:30 to send the report", NOW)).toEqual({ text: "send the report", at: new Date(2026, 10, 19, 16, 30).getTime(), repeat: "none" });
    expect(reminderRequest("remind me at 9 am to stand up", NOW)).toEqual({ text: "stand up", at: new Date(2026, 10, 20, 9, 0).getTime(), repeat: "none" });
    expect(reminderRequest("remind me to stretch at 3pm", NOW)).toEqual({ text: "stretch", at: new Date(2026, 10, 19, 15, 0).getTime(), repeat: "none" });
  });

  it("reads a repeat anywhere, in English and French", () => {
    const nine = new Date(2026, 10, 20, 9, 0).getTime();
    expect(reminderRequest("remind me every day at 9 am to stand up", NOW)).toEqual({ text: "stand up", at: nine, repeat: "daily" });
    expect(reminderRequest("remind me at 9 am to take vitamins every weekday", NOW)).toEqual({ text: "take vitamins", at: nine, repeat: "weekdays" });
    expect(reminderRequest("remind me weekly at 9 am to back up", NOW)?.repeat).toBe("weekly");
    expect(reminderRequest("rappelle-moi tous les jours à 9h00 de boire", NOW)?.repeat).toBe("daily");
  });

  it("refuses impossible times", () => {
    expect(reminderRequest("remind me at 25:00 to sleep", NOW)).toBeNull();
  });
});
