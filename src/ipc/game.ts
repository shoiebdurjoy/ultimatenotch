import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

/** Mirrors `GameStats` in `src-tauri/src/game.rs`. Percent, °C. */
export interface GameStats {
  cpu: number | null;
  gpu: number | null;
  ram: number | null;
  gpuTemp: number | null;
  vram: number | null;
}

export const setGameStrip = (on: boolean) => invoke<void>("game_strip", { on });
export const getGameStats = () => invoke<GameStats>("game_stats");

export function onGameStats(callback: (stats: GameStats) => void): Promise<UnlistenFn> {
  return listen<GameStats>("game://stats", (event) => callback(event.payload));
}
