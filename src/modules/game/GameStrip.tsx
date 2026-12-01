import { useEffect, useState } from "react";
import { getGameStats, onGameStats, type GameStats } from "../../ipc/game";
import type { Size } from "../../island/geometry";
import "./game.css";

/** Slim, so it covers as little of the game as possible. */
export const GAME_STRIP_SIZE: Size = [292, 26, 13];

/** Green when calm, amber when busy, red when maxed: one glance. */
export function loadTone(value: number | null, warm = 75, hot = 92): "calm" | "busy" | "hot" {
  if (value === null) return "calm";
  return value >= hot ? "hot" : value >= warm ? "busy" : "calm";
}

function Stat({ label, value, unit = "%", warm, hot }: { label: string; value: number | null; unit?: string; warm?: number; hot?: number }) {
  if (value === null) return null;
  return (
    <span className={`game-stat game-stat--${loadTone(value, warm, hot)}`}>
      <span className="game-label">{label}</span>
      <span className="game-value">
        {value}
        <span className="game-unit">{unit}</span>
      </span>
    </span>
  );
}

/** The strip over a fullscreen game: the PC's load, updated each second. */
export function GameStrip() {
  const [stats, setStats] = useState<GameStats | null>(null);
  useEffect(() => {
    let live = true;
    let stop: (() => void) | undefined;
    getGameStats().then((s) => live && setStats(s)).catch(() => {});
    onGameStats((s) => live && setStats(s))
      .then((u) => (live ? (stop = u) : u()))
      .catch(() => {});
    return () => {
      live = false;
      stop?.();
    };
  }, []);
  return (
    <div className="game-strip">
      {stats ? (
        <>
          <Stat label="CPU" value={stats.cpu} />
          <Stat label="GPU" value={stats.gpu} />
          <Stat label="" value={stats.gpuTemp} unit="°" warm={78} hot={86} />
          <Stat label="RAM" value={stats.ram} warm={85} hot={95} />
          <Stat label="VRAM" value={stats.vram} warm={85} hot={95} />
        </>
      ) : (
        <span className="game-label">…</span>
      )}
    </div>
  );
}
