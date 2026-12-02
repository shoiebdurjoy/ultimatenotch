/**
 * The Dock, like a Mac's: Start, your pinned apps, then the other apps
 * that are open, each with a dot while it runs. A click brings an app
 * forward, or minimizes it when it is already in front; an app that is not
 * open bounces while it starts. Hovering an app lists its windows, as the
 * taskbar does. After a divider, Recent: up to 3 apps used lately that
 * are neither pinned nor open, as a Mac's Dock shows. The open windows are read every 1.5 s, one cheap Windows call.
 */
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { invoke } from "@tauri-apps/api/core";
import { getLauncherApps, getLauncherRecent, launchApp, type LauncherApp } from "../ipc/launcher";
import { useSettings } from "../settings/store";
import { useGlassShape } from "../island/glass";
import "./dock.css";

const spring = { type: "spring", stiffness: 520, damping: 30 } as const;
const POLL_MS = 1500;

/** Mirrors `DockWindow` in `src-tauri/src/dock.rs`. */
export interface DockWindow {
  id: number;
  exe: string;
  app: string;
  icon: string;
  title: string;
  active: boolean;
}

/** Programs whose file name differs from their Start menu name. */
const ALIASES: Record<string, string> = { msedge: "edge", code: "visual studio code", explorer: "file explorer", winword: "word", powerpnt: "powerpoint" };

const squash = (s: string) => s.toLowerCase().replace(/[^a-z0-9]/g, "");

/** Whether a running program is this pinned app. */
export function sameApp(pinnedName: string, exe: string): boolean {
  const name = squash(pinnedName);
  const file = squash(ALIASES[exe] ?? exe);
  return name.length >= 2 && file.length >= 3 && (name.includes(file) || file.includes(name));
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

/** When each program was last seen open: the Dock's Recent, kept across restarts. */
export type Seen = Record<string, number>;
const SEEN_KEY = "dock.seen";

function loadSeen(): Seen {
  try {
    const raw = JSON.parse(localStorage.getItem(SEEN_KEY) ?? "{}");
    return raw && typeof raw === "object" ? (raw as Seen) : {};
  } catch {
    return {};
  }
}

/**
 * Up to 3 apps used lately that are neither pinned nor open, latest first:
 * those opened from the launcher, then those seen open before.
 */
export function recentApps(apps: LauncherApp[], launched: LauncherApp[], seen: Seen, pins: LauncherApp[], openExes: string[]): LauncherApp[] {
  const out: LauncherApp[] = [];
  const skip = (a: LauncherApp) => pins.some((p) => p.key === a.key) || openExes.some((exe) => sameApp(a.name, exe)) || out.some((o) => o.key === a.key);
  const byTime = Object.entries(seen).sort((a, b) => b[1] - a[1]);
  const candidates = [...launched, ...byTime.map(([exe]) => apps.find((a) => sameApp(a.name, exe))).filter((a): a is LauncherApp => !!a)];
  for (const a of candidates) {
    if (out.length >= 3) break;
    if (!skip(a)) out.push(a);
  }
  return out;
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
  const last = useRef("");
  useEffect(() => {
    let live = true;
    const load = () => {
      if (document.hidden) return;
      invoke<DockWindow[]>("dock_windows")
        .then((w) => {
          // Only a real change re-renders the dock.
          const key = w.map((x) => `${x.id}:${x.active ? 1 : 0}:${x.title}`).join("|");
          if (live && key !== last.current) {
            last.current = key;
            setList(w);
          }
        })
        .catch(() => {});
    };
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

function Icon({
  tile,
  bouncing,
  onOpen,
  onHover,
}: {
  tile: Tile;
  bouncing: boolean;
  onOpen: (tile: Tile) => void;
  onHover: (tile: Tile | null, el: HTMLElement | null) => void;
}) {
  const [failed, setFailed] = useState(false);
  const running = tile.windows.length > 0;
  const active = tile.windows.some((w) => w.active);
  return (
    <motion.button
      className={`dock-app ${active ? "dock-app--active" : ""}`}
      aria-label={tile.name}
      animate={{ y: bouncing ? -8 : 0 }}
      whileHover={{ y: -3 }}
      whileTap={{ scale: 0.9 }}
      transition={bouncing ? { y: { duration: 0.34, repeat: Infinity, repeatType: "reverse", ease: "easeOut" } } : spring}
      onClick={() => onOpen(tile)}
      onMouseEnter={(e) => onHover(tile, e.currentTarget)}
      onMouseLeave={() => onHover(null, null)}
    >
      {failed ? <span className="dock-letter">{tile.name.slice(0, 1).toUpperCase()}</span> : <img src={tile.icon} alt="" draggable={false} onError={() => setFailed(true)} />}
      {running && <motion.span className="dock-dot" initial={{ opacity: 0, scale: 0 }} animate={{ opacity: 1, scale: 1 }} />}
    </motion.button>
  );
}

export function Dock() {
  const settings = useSettings();
  const names = settings.widgets.dockApps;
  const theme = settings.widgets.dockTheme;
  const [apps, setApps] = useState<LauncherApp[]>([]);
  const windows = useWindows();
  // The app under the pointer, and where its window list goes.
  const [hover, setHover] = useState<{ key: string; x: number } | null>(null);
  const hideTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const popRef = useRef<HTMLDivElement>(null);
  const [bouncing, setBouncing] = useState<Record<string, number>>({});
  const dockRef = useRef<HTMLDivElement>(null);
  const time = useClock();

  const [launched, setLaunched] = useState<LauncherApp[]>([]);
  const [seen, setSeen] = useState<Seen>(loadSeen);
  useEffect(() => {
    getLauncherApps().then(setApps).catch(() => {});
  }, []);
  // Programs open now are remembered (time of last sighting), and the
  // launcher's recent list read again, whenever the open windows change.
  useEffect(() => {
    getLauncherRecent().then(setLaunched).catch(() => {});
    if (windows.length === 0) return;
    setSeen((prev) => {
      const next: Seen = { ...prev };
      const now = Date.now();
      for (const w of windows) if (w.exe) next[w.exe] = now;
      // The 20 latest are enough.
      const kept = Object.fromEntries(Object.entries(next).sort((a, b) => b[1] - a[1]).slice(0, 20));
      try {
        localStorage.setItem(SEEN_KEY, JSON.stringify(kept));
      } catch {
        /* storage blocked: Recent lives for the session */
      }
      return kept;
    });
  }, [windows]);
  // The dock draws its own frosted pill: no glass layer under it.
  useGlassShape(false, ".dock");
  useEffect(() => {
    document.documentElement.dataset.islandTheme = theme;
  }, [theme]);

  // Pinned first, each with its open windows; then open apps not pinned.
  const tiles = useMemo(() => {
    const pins = pinned(apps, names);
    const used = new Set<number>();
    const out: Tile[] = pins.map((p) => {
      // A window belongs to one pin only: the first that claims it.
      const own = windows.filter((w) => !used.has(w.id) && sameApp(p.name, w.exe));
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
    const recent: Tile[] = recentApps(apps, launched, seen, pins, windows.map((w) => w.exe)).map((a) => ({ key: `recent:${a.key}`, name: a.name, icon: a.icon, pinned: a, windows: [] }));
    return { pins: out, running: [...rest.values()].slice(0, 12), recent };
  }, [apps, names, windows, launched, seen]);

  // A bounce ends when the app's window shows, or after 6 s.
  useEffect(() => {
    const keys = Object.keys(bouncing);
    if (keys.length === 0) return;
    const ended = keys.filter((k) => {
      const tile = [...tiles.pins, ...tiles.recent].find((t) => t.key === k);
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

  // Only the pill takes clicks: the window's region follows it. Set
  // before the first paint (layout effect), from the list's final layout
  // size, not its animated one: it never shows cut at its first frame.
  useLayoutEffect(() => {
    const el = dockRef.current;
    if (!el) return;
    const send = () => {
      const pill = el.getBoundingClientRect();
      const rects: number[][] = [[pill.left, pill.top, pill.width, pill.height, parseFloat(getComputedStyle(el).borderTopLeftRadius) || 0]];
      const pop = popRef.current;
      if (pop && hover) {
        const w = pop.offsetWidth;
        rects.push([hover.x - w / 2, pop.offsetTop, w, pop.offsetHeight, 16]);
      }
      invoke("dock_region", { rects }).catch(() => {});
    };
    const observer = new ResizeObserver(send);
    observer.observe(el);
    if (popRef.current) observer.observe(popRef.current);
    const later = setTimeout(send, 600);
    send();
    return () => {
      observer.disconnect();
      clearTimeout(later);
    };
  }, [hover]);

  const hovered = hover ? [...tiles.pins, ...tiles.running, ...tiles.recent].find((t) => t.key === hover.key) : undefined;
  const onHover = (tile: Tile | null, node: HTMLElement | null) => {
    clearTimeout(hideTimer.current);
    if (tile && node) {
      const r = node.getBoundingClientRect();
      setHover({ key: tile.key, x: r.left + r.width / 2 });
    } else {
      // A moment to reach the list above.
      hideTimer.current = setTimeout(() => setHover(null), 250);
    }
  };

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

  const list = hovered && (
    <motion.div
      ref={popRef}
      key={hovered.key}
      className="dock-pop"
      style={{ left: hover?.x ?? 0, x: "-50%" }}
      initial={{ opacity: 0, y: 4 }}
      animate={{ opacity: 1, y: 0, scale: 1 }}
      // A breath of delay: the region is in place before it shows.
      transition={{ opacity: { duration: 0.16, delay: 0.06 }, y: { type: "spring", stiffness: 600, damping: 38, delay: 0.06 } }}
      onMouseEnter={() => clearTimeout(hideTimer.current)}
      onMouseLeave={() => onHover(null, null)}
    >
      <div className="dock-pop-head">{hovered.name}</div>
      {hovered.windows.length === 0 ? (
        <div className="dock-pop-empty">{"Click to open"}</div>
      ) : (
        hovered.windows.slice(0, 8).map((w) => (
          <button
            key={w.id}
            className={`dock-pop-row ${w.active ? "dock-pop-row--on" : ""}`}
            onClick={() => {
              invoke("dock_focus", { id: w.id }).catch(() => {});
              setHover(null);
            }}
          >
            <img src={w.icon} alt="" draggable={false} />
            <span>{w.title || hovered.name}</span>
          </button>
        ))
      )}
    </motion.div>
  );

  return (
    <>
    {list}
    <motion.div
      ref={dockRef}
      className="dock"
      initial={{ opacity: 0 }}
      animate={{ opacity: 1 }}
      transition={{ duration: 0.3 }}
    >
      <motion.button className="dock-start" title="Start" whileTap={{ scale: 0.9 }} transition={spring} onClick={() => invoke("dock_start_menu").catch(() => {})}>
        <svg width="18" height="18" viewBox="0 0 24 24" aria-hidden="true">
          <path fill="currentColor" d="M3 3h8.5v8.5H3zM12.5 3H21v8.5h-8.5zM3 12.5h8.5V21H3zM12.5 12.5H21V21h-8.5z" />
        </svg>
      </motion.button>
      <span className="dock-sep" />
      <div className="dock-apps">
        {tiles.pins.map((t) => (
          <Icon key={t.key} tile={t} bouncing={t.key in bouncing} onOpen={open} onHover={onHover} />
        ))}
        {tiles.running.length > 0 && <span className="dock-sep" />}
        {tiles.running.map((t) => (
          <Icon key={t.key} tile={t} bouncing={false} onOpen={open} onHover={onHover} />
        ))}
        {tiles.recent.length > 0 && <span className="dock-sep" title="Recent" />}
        <AnimatePresence initial={false}>
          {tiles.recent.map((t) => (
            <motion.div key={t.key} className="dock-recent" initial={{ opacity: 0, scale: 0.6 }} animate={{ opacity: 1, scale: 1 }} exit={{ opacity: 0, scale: 0.6 }} transition={spring}>
              <Icon tile={t} bouncing={t.key in bouncing} onOpen={open} onHover={onHover} />
            </motion.div>
          ))}
        </AnimatePresence>
      </div>
      <span className="dock-sep" />
      <span className="dock-clock">{time}</span>
    </motion.div>
    </>
  );
}
