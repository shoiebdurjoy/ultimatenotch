/**
 * The Dock, like a Mac's: Start, your pinned apps, then the other apps
 * that are open, each with a dot while it runs. A click brings an app
 * forward, or minimizes it when it is already in front; an app that is not
 * open bounces while it starts. Icons magnify as the pointer sweeps over
 * them. The open windows are read every 1.5 s, one cheap Windows call.
 */
import { useEffect, useMemo, useRef, useState } from "react";
import { motion } from "motion/react";
import { invoke } from "@tauri-apps/api/core";
import { getLauncherApps, launchApp, type LauncherApp } from "../ipc/launcher";
import { useSettings } from "../settings/store";
import { useGlassShape } from "../island/glass";
import "./dock.css";

const spring = { type: "spring", stiffness: 520, damping: 30 } as const;
const POLL_MS = 1500;
/** How far magnification reaches, and how much bigger the icon under the pointer gets. */
const REACH = 110;
const GROW = 0.55;

/** Mirrors `DockWindow` in `src-tauri/src/dock.rs`. */
export interface DockWindow {
  id: number;
  exe: string;
  app: string;
  icon: string;
  active: boolean;
}

/** Programs whose file name differs from their Start menu name. */
const ALIASES: Record<string, string> = { msedge: "edge", code: "visual studio code", explorer: "file explorer", winword: "word", powerpnt: "powerpoint" };

const squash = (s: string) => s.toLowerCase().replace(/[^a-z0-9]/g, "");

/** Whether a running program is this pinned app. */
export function sameApp(pinnedName: string, exe: string): boolean {
  const name = squash(pinnedName);
  const file = squash(ALIASES[exe] ?? exe);
  return file.length >= 3 && (name.includes(file) || file.includes(name));
}

/** The apps to show: those named in the settings, in their order. */
export function pinned(apps: LauncherApp[], names: string[]): LauncherApp[] {
  const out: LauncherApp[] = [];
  for (const name of names) {
    const wanted = name.trim().toLowerCase();
    if (!wanted) continue;
    const hit = apps.find((a) => a.name.toLowerCase() === wanted) ?? apps.find((a) => a.name.toLowerCase().startsWith(wanted));
    if (hit && !out.includes(hit)) out.push(hit);
  }
  return out.slice(0, 10);
}

/** The scale of an icon whose centre is `distance` px from the pointer. */
export function magnify(distance: number | null): number {
  if (distance === null) return 1;
  const t = Math.max(0, 1 - (distance / REACH) ** 2);
  return 1 + GROW * t;
}

function useClock(): string {
  const [now, setNow] = useState(() => new Date());
  useEffect(() => {
    let t: ReturnType<typeof setTimeout>;
    const tick = () => {
      setNow(new Date());
      t = setTimeout(tick, 60_000 - (Date.now() % 60_000) + 20);
    };
    t = setTimeout(tick, 60_000 - (Date.now() % 60_000) + 20);
    return () => clearTimeout(t);
  }, []);
  return now.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

function useWindows(): DockWindow[] {
  const [list, setList] = useState<DockWindow[]>([]);
  useEffect(() => {
    let live = true;
    const load = () =>
      invoke<DockWindow[]>("dock_windows")
        .then((w) => {
          if (live) setList(w);
        })
        .catch(() => {});
    load();
    const timer = setInterval(load, POLL_MS);
    return () => {
      live = false;
      clearInterval(timer);
    };
  }, []);
  return list;
}

interface Tile {
  key: string;
  name: string;
  icon: string;
  pinned: LauncherApp | null;
  windows: DockWindow[];
}

function Icon({ tile, pointerX, bouncing, onOpen }: { tile: Tile; pointerX: number | null; bouncing: boolean; onOpen: (tile: Tile) => void }) {
  const ref = useRef<HTMLButtonElement>(null);
  const [failed, setFailed] = useState(false);
  const box = ref.current?.getBoundingClientRect();
  const centre = box ? box.left + box.width / 2 : null;
  const scale = magnify(pointerX === null || centre === null ? null : Math.abs(pointerX - centre));
  const running = tile.windows.length > 0;
  const active = tile.windows.some((w) => w.active);
  return (
    <motion.button
      ref={ref}
      className={`dock-app ${active ? "dock-app--active" : ""}`}
      title={tile.name}
      animate={{ scale, y: -(scale - 1) * 22 + (bouncing ? -14 : 0) }}
      transition={bouncing ? { y: { duration: 0.34, repeat: Infinity, repeatType: "reverse", ease: "easeOut" }, scale: spring } : spring}
      onClick={() => onOpen(tile)}
    >
      {failed ? <span className="dock-letter">{tile.name.slice(0, 1)}</span> : <img src={tile.icon} alt="" draggable={false} onError={() => setFailed(true)} />}
      {running && <motion.span className="dock-dot" initial={{ opacity: 0, scale: 0 }} animate={{ opacity: 1, scale: 1 }} />}
    </motion.button>
  );
}

export function Dock() {
  const settings = useSettings();
  const names = settings.widgets.dockApps;
  const theme = settings.general.theme;
  const [apps, setApps] = useState<LauncherApp[]>([]);
  const windows = useWindows();
  const [pointerX, setPointerX] = useState<number | null>(null);
  const [bouncing, setBouncing] = useState<Record<string, number>>({});
  const dockRef = useRef<HTMLDivElement>(null);
  const time = useClock();

  useEffect(() => {
    getLauncherApps().then(setApps).catch(() => {});
  }, []);
  useGlassShape(theme === "glass", ".dock");
  useEffect(() => {
    document.documentElement.dataset.islandTheme = theme;
  }, [theme]);

  // Pinned first, each with its open windows; then open apps not pinned.
  const tiles = useMemo(() => {
    const pins = pinned(apps, names);
    const used = new Set<number>();
    const out: Tile[] = pins.map((p) => {
      const own = windows.filter((w) => sameApp(p.name, w.exe));
      own.forEach((w) => used.add(w.id));
      return { key: `pin:${p.key}`, name: p.name, icon: p.icon, pinned: p, windows: own };
    });
    const rest = new Map<string, Tile>();
    for (const w of windows) {
      if (used.has(w.id)) continue;
      const t = rest.get(w.app) ?? { key: `run:${w.app}`, name: w.exe, icon: w.icon, pinned: null, windows: [] };
      t.windows.push(w);
      rest.set(w.app, t);
    }
    return { pins: out, running: [...rest.values()].slice(0, 12) };
  }, [apps, names, windows]);

  // A bounce ends when the app's window shows, or after 6 s.
  useEffect(() => {
    const keys = Object.keys(bouncing);
    if (keys.length === 0) return;
    const ended = keys.filter((k) => {
      const tile = tiles.pins.find((t) => t.key === k);
      return (tile && tile.windows.length > 0) || Date.now() - bouncing[k] > 6000;
    });
    if (ended.length > 0) {
      setBouncing((b) => {
        const next = { ...b };
        ended.forEach((k) => delete next[k]);
        return next;
      });
      return;
    }
    const timer = setTimeout(() => setBouncing((b) => ({ ...b })), 1000);
    return () => clearTimeout(timer);
  }, [tiles, bouncing]);

  // Only the pill takes clicks: the window's region follows it.
  useEffect(() => {
    const el = dockRef.current;
    if (!el) return;
    const send = () => {
      const r = el.getBoundingClientRect();
      invoke("dock_region", { x: r.left, y: r.top, width: r.width, height: r.height }).catch(() => {});
    };
    const observer = new ResizeObserver(send);
    observer.observe(el);
    const later = setTimeout(send, 600);
    send();
    return () => {
      observer.disconnect();
      clearTimeout(later);
    };
  }, []);

  const open = (tile: Tile) => {
    if (tile.windows.length > 0) {
      // In front already: the next of its windows, or minimize the only one.
      const i = tile.windows.findIndex((w) => w.active);
      const target = i >= 0 && tile.windows.length > 1 ? tile.windows[(i + 1) % tile.windows.length] : tile.windows[0];
      invoke("dock_focus", { id: target.id }).catch(() => {});
    } else if (tile.pinned) {
      const key = tile.key;
      setBouncing((b) => ({ ...b, [key]: Date.now() }));
      launchApp(tile.pinned.key).catch(() => {});
    }
  };

  return (
    <motion.div
      ref={dockRef}
      className="dock"
      initial={{ opacity: 0 }}
      animate={{ opacity: 1 }}
      transition={{ duration: 0.3 }}
      onMouseMove={(e) => setPointerX(e.clientX)}
      onMouseLeave={() => setPointerX(null)}
    >
      <motion.button className="dock-start" title="Start" whileTap={{ scale: 0.9 }} transition={spring} onClick={() => invoke("dock_start_menu").catch(() => {})}>
        <svg width="18" height="18" viewBox="0 0 24 24" aria-hidden="true">
          <path fill="currentColor" d="M3 3h8.5v8.5H3zM12.5 3H21v8.5h-8.5zM3 12.5h8.5V21H3zM12.5 12.5H21V21h-8.5z" />
        </svg>
      </motion.button>
      <span className="dock-sep" />
      <div className="dock-apps">
        {tiles.pins.map((t) => (
          <Icon key={t.key} tile={t} pointerX={pointerX} bouncing={t.key in bouncing} onOpen={open} />
        ))}
        {tiles.running.length > 0 && <span className="dock-sep" />}
        {tiles.running.map((t) => (
          <Icon key={t.key} tile={t} pointerX={pointerX} bouncing={false} onOpen={open} />
        ))}
      </div>
      <span className="dock-sep" />
      <span className="dock-clock">{time}</span>
    </motion.div>
  );
}
