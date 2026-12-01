import { invoke } from "@tauri-apps/api/core";
import type { GameStats } from "./game";

export const getWidgetStats = () => invoke<GameStats>("widgets_stats");
export const toggleDrawer = (url: string) => invoke<boolean>("drawer_toggle", { url });
export const closeDrawer = () => invoke<void>("drawer_close");
export const startDeck = () => invoke<import("./shelf").PhoneLink>("deck_start");
export const stopDeck = () => invoke<void>("deck_stop");
export const setDock = (on: boolean, hideTaskbar: boolean) => invoke<void>("dock_set", { on, hideTaskbar });
export const setWallpaper = (path: string) => invoke<void>("wallpaper_set", { path });

export interface Weather {
  temp: number;
  high: number;
  low: number;
  /** WMO weather code. */
  code: number;
  day: boolean;
}

/** Open-Meteo: free, no key, no account. Only the chosen city's coordinates are sent. */
export async function weatherAt(lat: number, lon: number): Promise<Weather> {
  const url = `https://api.open-meteo.com/v1/forecast?latitude=${lat.toFixed(2)}&longitude=${lon.toFixed(2)}&current=temperature_2m,weather_code,is_day&daily=temperature_2m_max,temperature_2m_min&forecast_days=1&timezone=auto`;
  const r = await fetch(url);
  if (!r.ok) throw new Error(String(r.status));
  const j = await r.json();
  return {
    temp: j.current.temperature_2m,
    code: j.current.weather_code,
    day: j.current.is_day === 1,
    high: j.daily.temperature_2m_max[0],
    low: j.daily.temperature_2m_min[0],
  };
}

export interface Place {
  name: string;
  country: string;
  lat: number;
  lon: number;
}

/** Finds a city by name (Open-Meteo geocoding). */
export async function findPlaces(name: string): Promise<Place[]> {
  const r = await fetch(`https://geocoding-api.open-meteo.com/v1/search?count=5&name=${encodeURIComponent(name)}`);
  if (!r.ok) return [];
  const j = await r.json();
  return (j.results ?? []).map((p: { name: string; country?: string; latitude: number; longitude: number }) => ({
    name: p.name,
    country: p.country ?? "",
    lat: p.latitude,
    lon: p.longitude,
  }));
}

/** A glyph for a WMO weather code. */
export function weatherGlyph(code: number, day = true): string {
  if (code === 0) return day ? "☀️" : "🌙";
  if (code <= 2) return day ? "🌤️" : "☁️";
  if (code === 3) return "☁️";
  if (code <= 48) return "🌫️";
  if (code <= 67 || (code >= 80 && code <= 82)) return "🌧️";
  if (code <= 77 || code === 85 || code === 86) return "❄️";
  return "⛈️";
}
