/**
 * The Dock, like a Mac's: Start, your pinned apps, the other apps that are
 * open, then after a divider Recent, the 3 apps you opened last that are
 * not pinned (they stay, open or not). Icons are drawn from 128 px images,
 * sharp at any magnification; they grow under the pointer as on a Mac.
 *
 * A click brings an app forward (or minimizes it when it is in front); an
 * app that is not open bounces while it starts. Hovering lists its windows.
 * Right-click: Keep in Dock / Remove from Dock. Drag a pinned app up and out
 * of the Dock to remove it. Pins are saved in the settings, so they stay.
 * The open windows are read every 1.5 s, one cheap Windows call.
 */
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode, type PointerEvent as ReactPointerEvent } from "react";
import { AnimatePresence, motion, useMotionValue, useSpring, useTransform, type MotionValue } from "motion/react";
import { invoke } from "@tauri-apps/api/core";
import { getLauncherApps, getLauncherRecent, launchApp, type LauncherApp } from "../ipc/launcher";
import { updateSettings, useSettings } from "../settings/store";
import { useGlassShape } from "../island/glass";
import "./dock.css";

const spring = { type: "spring", stiffness: 520, damping: 30 } as const;
const POLL_MS = 1500;
/** Icon size at rest and right under the pointer, as on a Mac. */
const BASE = 48;
const PEAK = 76;
/** How far (px) the magnification reaches either side of the pointer. */
const REACH = 150;
/** Room above the pill the region opens while the pointer is on it. */
const LIFT = PEAK - BASE + 12;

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
  return out.slice(0, 16);
}

/** The sharp, large version of an icon (the backend serves 128 px). */
export const hd = (icon: string) => (icon && !icon.endsWith("@hd") ? `${icon}@hd` : icon);

/** When each program was last opened: the Dock's Recent, kept across restarts. */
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

/** Programs that just appeared get the time now; the others keep theirs. */
export function markOpened(seen: Seen, before: string[], now: string[], at: number): Seen {
  const next: Seen = { ...seen };
  for (const exe of now) if (exe && (!before.includes(exe) || !(exe in next))) next[exe] = at;
  return Object.fromEntries(
    Object.entries(next)
      .sort((a, b) => b[1] - a[1])
      .slice(0, 20),
  );
}

/**
 * The 3 apps opened last that are not pinned, latest first, open or not:
 * those opened from the launcher, then those seen opening.
 */
export function recentApps(apps: LauncherApp[], launched: LauncherApp[], seen: Seen, pins: LauncherApp[]): LauncherApp[] {
  const out: LauncherApp[] = [];
  const skip = (a: LauncherApp) => pins.some((p) => p.key === a.key) || out.some((o) => o.key === a.key);
  const byTime = Object.entries(seen).sort((a, b) => b[1] - a[1]);
  const candidates = [...launched, ...byTime.map(([exe]) => apps.find((a) => sameApp(a.name, exe))).filter((a): a is LauncherApp => !!a)];
  for (const a of candidates) {
    if (out.length >= 3) break;
    if (!skip(a)) out.push(a);
  }
  return out;
}

/** Adds an app to the pins (once, at the end), or takes it out. */
export function withPin(names: string[], name: string, keep: boolean): string[] {
  const rest = names.filter((n) => n.trim().toLowerCase() !== name.toLowerCase());
  return keep ? [...rest, name] : rest;
}

const setPins = (change: (names: string[]) => string[]) =>
  updateSettings((s) => ({ ...s, widgets: { ...s.widgets, dockApps: change(s.widgets.dockApps) } })).catch(() => {});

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
  /** The app to start; null when only a window is known. */
  app: LauncherApp | null;
  isPinned: boolean;
  windows: DockWindow[];
}

function Icon({
  tile,
  bouncing,
  pointer,
  onOpen,
  onHover,
  onMenu,
  onDrag,
}: {
  tile: Tile;
  bouncing: boolean;
  pointer: MotionValue<number>;
  onOpen: (tile: Tile) => void;
  onHover: (tile: Tile | null, el: HTMLElement | null) => void;
  onMenu: (tile: Tile, el: HTMLElement) => void;
  onDrag: (on: boolean) => void;
}) {
  const ref = useRef<HTMLButtonElement>(null);
  const [failed, setFailed] = useState(false);
  const [leaving, setLeaving] = useState(false);
  const drag = useRef<{ y: number; moved: boolean } | null>(null);
  const lift = useMotionValue(0);
  const running = tile.windows.length > 0;
  const active = tile.windows.some((w) => w.active);
  // Magnification: the icon's size follows the pointer's distance.
  const target = useTransform(pointer, (x) => {
    const r = ref.current?.getBoundingClientRect();
    if (!r || !Number.isFinite(x)) return BASE;
    const t = Math.max(0, 1 - Math.abs(x - (r.left + r.width / 2)) / REACH);
    return BASE + (PEAK - BASE) * (0.5 - 0.5 * Math.cos(Math.PI * t));
  });
  const size = useSpring(target, { stiffness: 420, damping: 32, mass: 0.4 });

  const down = (e: ReactPointerEvent<HTMLButtonElement>) => {
    if (e.button !== 0 || !tile.isPinned) return;
    drag.current = { y: e.clientY, moved: false };
    e.currentTarget.setPointerCapture(e.pointerId);
    onDrag(true);
  };
  const move = (e: ReactPointerEvent<HTMLButtonElement>) => {
    if (!drag.current) return;
    const dy = Math.min(0, e.clientY - drag.current.y);
    if (dy < -6) drag.current.moved = true;
    lift.set(dy);
  };
  const up = () => {
    const d = drag.current;
    drag.current = null;
    // Dragged up out of the Dock: removed, with a puff.
    if (d?.moved && lift.get() < -56 && tile.app) {
      const name = tile.app.name;
      setLeaving(true);
      setTimeout(() => setPins((names) => withPin(names, name, false)), 220);
      onDrag(false);
      return;
    }
    lift.set(0);
    onDrag(false);
  };

  return (
    <motion.button
      ref={ref}
      className={`dock-app ${active ? "dock-app--active" : ""}`}
      aria-label={tile.name}
      style={{ width: size, height: size, y: lift }}
      animate={leaving ? { opacity: 0, scale: 0.3, filter: "blur(6px)" } : { opacity: 1, scale: 1, filter: "blur(0px)" }}
      exit={{ opacity: 0, scale: 0.3 }}
      whileTap={{ scale: 0.92 }}
      transition={{ duration: 0.2 }}
      onPointerDown={down}
      onPointerMove={move}
      onPointerUp={up}
      onPointerCancel={up}
      onClick={(e) => {
        // A drag is not a click: the icon springs back instead.
        if (lift.get() < -6) {
          e.preventDefault();
          lift.set(0);
          return;
        }
        onOpen(tile);
      }}
      onContextMenu={(e) => {
        e.preventDefault();
        onMenu(tile, e.currentTarget);
      }}
      onMouseEnter={(e) => onHover(tile, e.currentTarget)}
      onMouseLeave={() => onHover(null, null)}
    >
      <motion.span
        className="dock-face"
        animate={{ y: bouncing ? -14 : 0 }}
        transition={bouncing ? { y: { duration: 0.34, repeat: Infinity, repeatType: "reverse", ease: "easeOut" } } : spring}
      >
        {failed || !tile.icon ? (
          <span className="dock-letter">{tile.name.slice(0, 1).toUpperCase()}</span>
        ) : (
          <img src={hd(tile.icon)} alt="" draggable={false} decoding="async" onError={() => setFailed(true)} />
        )}
      </motion.span>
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
  const [menu, setMenu] = useState<{ key: string; x: number } | null>(null);
  const hideTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const popRef = useRef<HTMLDivElement>(null);
  const [bouncing, setBouncing] = useState<Record<string, number>>({});
  const dockRef = useRef<HTMLDivElement>(null);
  const lastRegion = useRef("");
  const pointer = useMotionValue(Infinity);
  // While the pointer is on the Dock, the region opens above it for the
  // magnified icons.
  const [hot, setHot] = useState(false);
  // While a pinned icon is dragged up, the whole room above takes the pointer.
  const [dragging, setDragging] = useState(false);
  const time = useClock();
  const [launched, setLaunched] = useState<LauncherApp[]>([]);
  const [seen, setSeen] = useState<Seen>(loadSeen);
  const lastExes = useRef<string[] | null>(null);

  useEffect(() => {
    getLauncherApps().then(setApps).catch(() => {});
  }, []);
  // The dock draws its own frosted pill: no glass layer under it.
  useGlassShape(false, ".dock");
  useEffect(() => {
    document.documentElement.dataset.islandTheme = theme;
  }, [theme]);
  // Programs that open are remembered (when they opened), and the
  // launcher's recent list read again, whenever the open windows change.
  useEffect(() => {
    getLauncherRecent().then(setLaunched).catch(() => {});
    const exes = [...new Set(windows.map((w) => w.exe).filter(Boolean))];
    // The first list after a start: open already, not newly opened.
    const before = lastExes.current ?? exes;
    lastExes.current = exes;
    if (exes.length === 0) return;
    setSeen((prev) => {
      const kept = markOpened(prev, before, exes, Date.now());
      try {
        localStorage.setItem(SEEN_KEY, JSON.stringify(kept));
      } catch {
        /* storage blocked: Recent lives for the session */
      }
      return kept;
    });
  }, [windows]);

  // Pinned first, each with its open windows; Recent claims its open
  // windows next (it keeps them, with their dot); then other open apps.
  const tiles = useMemo(() => {
    const pins = pinned(apps, names);
    const used = new Set<number>();
    const claim = (a: LauncherApp) => {
      // A window belongs to one tile only: the first that claims it.
      const own = windows.filter((w) => !used.has(w.id) && sameApp(a.name, w.exe));
      own.forEach((w) => used.add(w.id));
      return own;
    };
    const out: Tile[] = pins.map((p) => ({ key: `pin:${p.key}`, name: p.name, icon: p.icon, app: p, isPinned: true, windows: claim(p) }));
    const recent: Tile[] = recentApps(apps, launched, seen, pins).map((a) => ({ key: `recent:${a.key}`, name: a.name, icon: a.icon, app: a, isPinned: false, windows: claim(a) }));
    const rest = new Map<string, Tile>();
    for (const w of windows) {
      if (used.has(w.id)) continue;
      const app = apps.find((a) => sameApp(a.name, w.exe)) ?? null;
      const t = rest.get(w.app) ?? { key: `run:${w.app}`, name: app?.name ?? w.exe, icon: app?.icon ?? w.icon, app, isPinned: false, windows: [] };
      t.windows.push(w);
      rest.set(w.app, t);
    }
    return { pins: out, running: [...rest.values()].slice(0, 12), recent };
  }, [apps, names, windows, launched, seen]);
  const all = useMemo(() => [...tiles.pins, ...tiles.running, ...tiles.recent], [tiles]);

  // A bounce ends when the app's window shows, or after 6 s.
  useEffect(() => {
    const keys = Object.keys(bouncing);
    if (keys.length === 0) return;
    const ended = keys.filter((k) => {
      const tile = all.find((t) => t.key === k);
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
  }, [all, bouncing]);

  // Only the pill takes clicks (and, while the pointer is on it, the room
  // above for magnified icons). Set before the first paint (layout
  // effect), from the layout size, not an animated one.
  useLayoutEffect(() => {
    const el = dockRef.current;
    if (!el) return;
    const send = () => {
      const pill = el.getBoundingClientRect();
      const radius = parseFloat(getComputedStyle(el).borderTopLeftRadius) || 0;
      const rects: number[][] = [[pill.left, pill.top, pill.width, pill.height, radius]];
      if (dragging) rects.push([pill.left, 0, pill.width, pill.top + radius, 0]);
      else if (hot) rects.push([pill.left, pill.top - LIFT, pill.width, LIFT + radius, 0]);
      const pop = popRef.current;
      const at = menu ?? hover;
      if (pop && at) {
        const w = pop.offsetWidth;
        rects.push([at.x - w / 2, pop.offsetTop, w, pop.offsetHeight, 16]);
      }
      const key = rects.map((r) => r.map(Math.round).join(",")).join("|");
      if (key === lastRegion.current) return;
      lastRegion.current = key;
      invoke("dock_region", { rects }).catch(() => {});
    };
    // Magnifying widens the pill every frame: one send per frame at most.
    let frame = 0;
    const schedule = () => {
      if (!frame)
        frame = requestAnimationFrame(() => {
          frame = 0;
          send();
        });
    };
    const observer = new ResizeObserver(schedule);
    observer.observe(el);
    if (popRef.current) observer.observe(popRef.current);
    const later = setTimeout(send, 600);
    send();
    return () => {
      observer.disconnect();
      clearTimeout(later);
      cancelAnimationFrame(frame);
    };
  }, [hover, menu, hot, dragging]);

  const hovered = !menu && hover ? all.find((t) => t.key === hover.key) : undefined;
  const menuTile = menu ? all.find((t) => t.key === menu.key) : undefined;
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
  const onMenu = (tile: Tile, node: HTMLElement) => {
    const r = node.getBoundingClientRect();
    setMenu({ key: tile.key, x: r.left + r.width / 2 });
    // Closes unless the pointer reaches it.
    clearTimeout(hideTimer.current);
    hideTimer.current = setTimeout(() => setMenu(null), 1500);
  };
  const pin = (tile: Tile, keep: boolean) => {
    if (tile.app) {
      const name = tile.app.name;
      setPins((n) => withPin(n, name, keep));
    }
    setMenu(null);
  };

  const open = (tile: Tile) => {
    setMenu(null);
    if (tile.windows.length > 0) {
      // In front already: the next of its windows, or minimize the only one.
      const i = tile.windows.findIndex((w) => w.active);
      const target = i >= 0 && tile.windows.length > 1 ? tile.windows[(i + 1) % tile.windows.length] : tile.windows[0];
      invoke("dock_focus", { id: target.id }).catch(() => {});
    } else if (tile.app) {
      const key = tile.key;
      setBouncing((b) => ({ ...b, [key]: Date.now() }));
      launchApp(tile.app.key).catch(() => {});
    }
  };

  const popover = (key: string, x: number, body: ReactNode) => (
    <motion.div
      ref={popRef}
      key={key}
      className="dock-pop"
      style={{ left: x, x: "-50%" }}
      initial={{ opacity: 0, y: 4, scale: 0.97 }}
      animate={{ opacity: 1, y: 0, scale: 1 }}
      // A breath of delay: the region is in place before it shows.
      transition={{ opacity: { duration: 0.16, delay: 0.06 }, y: { type: "spring", stiffness: 600, damping: 38, delay: 0.06 } }}
      onMouseEnter={() => clearTimeout(hideTimer.current)}
      onMouseLeave={() => (menu ? setMenu(null) : onHover(null, null))}
    >
      {body}
    </motion.div>
  );

  let list: ReactNode = null;
  if (menuTile && menu) {
    list = popover(
      `menu:${menuTile.key}`,
      menu.x,
      <>
        <div className="dock-pop-head">{menuTile.name}</div>
        <button className="dock-pop-row" onClick={() => open(menuTile)}>
          <span>{menuTile.windows.length > 0 ? "Show" : "Open"}</span>
        </button>
        {menuTile.app && (
          <button className="dock-pop-row" onClick={() => pin(menuTile, !menuTile.isPinned)}>
            <span>{menuTile.isPinned ? "Remove from Dock" : "Keep in Dock"}</span>
          </button>
        )}
      </>,
    );
  } else if (hovered && hover) {
    list = popover(
      hovered.key,
      hover.x,
      hovered.windows.length === 0 ? (
        <div className="dock-pop-head dock-pop-name">{hovered.name}</div>
      ) : (
        <>
          <div className="dock-pop-head">{hovered.name}</div>
          {hovered.windows.slice(0, 8).map((w) => (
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
          ))}
        </>
      ),
    );
  }

  const icon = (t: Tile) => <Icon key={t.key} tile={t} bouncing={t.key in bouncing} pointer={pointer} onOpen={open} onHover={onHover} onMenu={onMenu} onDrag={setDragging} />;

  return (
    <>
      {list}
      <motion.div
        ref={dockRef}
        className="dock"
        initial={{ opacity: 0 }}
        animate={{ opacity: 1 }}
        transition={{ duration: 0.3 }}
        onMouseMove={(e) => pointer.set(e.clientX)}
        onMouseEnter={() => setHot(true)}
        onMouseLeave={() => {
          pointer.set(Infinity);
          setHot(false);
          if (menu) {
            clearTimeout(hideTimer.current);
            hideTimer.current = setTimeout(() => setMenu(null), 400);
          }
        }}
        onContextMenu={(e) => e.preventDefault()}
      >
        <motion.button className="dock-start" title="Start" whileTap={{ scale: 0.9 }} transition={spring} onClick={() => invoke("dock_start_menu").catch(() => {})}>
          <svg width="20" height="20" viewBox="0 0 24 24" aria-hidden="true">
            <path fill="currentColor" d="M3 3h8.5v8.5H3zM12.5 3H21v8.5h-8.5zM3 12.5h8.5V21H3zM12.5 12.5H21V21h-8.5z" />
          </svg>
        </motion.button>
        <motion.button className="dock-start" title="Task View: all open windows" aria-label="Task View" whileTap={{ scale: 0.9 }} transition={spring} onClick={() => invoke("dock_task_view").catch(() => {})}>
          <svg width="22" height="22" viewBox="0 0 24 24" aria-hidden="true">
            <rect x="3" y="5" width="11" height="14" rx="2.5" fill="none" stroke="currentColor" strokeWidth="1.8" />
            <path fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" d="M17.5 7v10M21 9v6" />
          </svg>
        </motion.button>
        <span className="dock-sep" />
        <div className="dock-apps">
          <AnimatePresence initial={false}>{tiles.pins.map(icon)}</AnimatePresence>
          {tiles.running.length > 0 && <span className="dock-sep" />}
          {tiles.running.map(icon)}
          {tiles.recent.length > 0 && <span className="dock-sep" title="Recent" />}
          <AnimatePresence initial={false}>{tiles.recent.map(icon)}</AnimatePresence>
        </div>
        <span className="dock-sep" />
        <span className="dock-clock">{time}</span>
      </motion.div>
    </>
  );
}
