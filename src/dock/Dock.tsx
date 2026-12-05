/**
 * The Dock, like a Mac's: Start, your pinned apps, the other apps that are
 * open, then after a divider Recent, the 3 apps you opened last that are
 * not pinned (they stay, open or not). Icons are drawn from 128 px images,
 * sharp at any magnification; they grow under the pointer as on a Mac.
 *
 * A click brings an app forward (or minimizes it when it is in front); an
 * app that is not open bounces while it starts. Hovering lists its windows.
 * The ^ by the clock opens Windows' hidden icons (apps running in the
 * background), as the taskbar's does.
 * Right-click: Keep in Dock / Remove from Dock. Drag a pinned app up and out
 * of the Dock to remove it. Pins are saved in the settings, so they stay.
 * The open windows are read every 1.5 s, one cheap Windows call.
 */
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode, type PointerEvent as ReactPointerEvent } from "react";
import { AnimatePresence, motion, useMotionValue, useSpring, useTransform, type MotionValue } from "motion/react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { listen } from "@tauri-apps/api/event";
import { getLauncherApps, getLauncherRecent, launchApp, type LauncherApp } from "../ipc/launcher";
import { updateSettings, useSettings } from "../settings/store";
import { useGlassShape } from "../island/glass";
import "./dock.css";

const spring = { type: "spring", stiffness: 520, damping: 30 } as const;
const POLL_MS = 1500;
/** Icon size at rest and right under the pointer, as on a Mac. */
const BASE = 40;
const PEAK = 65;
/** The largest icon size, for the room the region opens above the pill. */
const SIZES_MAX = 50;
/** Grace pause before an auto-hiding or dodging Dock slides back down after the pointer leaves. */
const IDLE_HIDE_MS = 400;
/** The window's width the Dock may fill (its window is 1200 px wide). */
const ROOM = 1160;
/** Width the Dock takes besides its icons: Start, tray, clock, Show Desktop, dividers. */
const CHROME = 210;

/**
 * The icons' size at rest for `count` apps: `max` while they fit, then
 * smaller (down to 26 px) so the Dock never runs off its room, as a Mac's
 * shrinks when it fills.
 */
export function fitSize(count: number, room = ROOM, max = BASE): number {
  const gap = 10;
  const each = (room - CHROME) / Math.max(1, count) - gap;
  return Math.max(26, Math.min(max, Math.floor(each)));
}

/** The icon size each Dock size asks for. */
export const SIZES = { small: 32, medium: 40, large: 50 } as const;

/** How far (px) the magnification reaches either side of the pointer. */
const REACH = 150;
/** Room above the pill the region opens while the pointer is on it. */
const LIFT = Math.round(SIZES_MAX * (PEAK / BASE)) - 30 + 12;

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
const ALIASES: Record<string, string> = {
  msedge: "edge",
  code: "visual studio code",
  explorer: "file explorer",
  winword: "word",
  powerpnt: "powerpoint",
};

const squash = (s: string) => s.toLowerCase().replace(/[^a-z0-9]/g, "");
const words = (s: string) => s.toLowerCase().split(/[^a-z0-9]+/).filter(Boolean);

/** Whether a running program is this pinned app (word-boundary safe: "photos" never matches "Photoshop"). */
export function sameApp(pinnedName: string, exe: string): boolean {
  const name = squash(pinnedName);
  const resolved = ALIASES[exe] ?? exe;
  const file = squash(resolved);
  if (name.length < 2 || file.length < 3) return false;
  if (name === file) return true;
  const nameWords = words(pinnedName);
  const fileWords = words(resolved);
  if (nameWords.includes(file)) return true;
  if (fileWords.length >= 2 && fileWords.every((w) => nameWords.includes(w))) return true;
  return false;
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

/** A pin kept by its path ("C:\…\app.exe") rather than an app's name. */
export const isPath = (pin: string) => /^[a-z]:[\\/]/i.test(pin) || pin.startsWith("\\\\");
/** "C:\Apps\Tool.lnk" → "Tool". */
export const stemOf = (path: string) => (path.split(/[\\/]/).pop() ?? path).replace(/\.[^.]+$/, "");

/** An icon at exactly `px` device pixels: Windows' own drawing for that size. */
export const sized = (icon: string, px: number) => (icon && !icon.includes("@") ? `${icon}@s${Math.round(px)}` : icon);

/** The sharp, large version of an icon (the backend serves 256 px). */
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

/** Learned app usage (frecency): score decays with a 7-day half-life so frequently used apps rise automatically. */
export type Usage = Record<string, { score: number; at: number }>;
const USAGE_KEY = "dock.usage";
const HALF_LIFE_MS = 7 * 24 * 60 * 60 * 1000;

function loadUsage(): Usage {
  try {
    const raw = JSON.parse(localStorage.getItem(USAGE_KEY) ?? "{}");
    return raw && typeof raw === "object" ? (raw as Usage) : {};
  } catch {
    return {};
  }
}

export function frecencyScore(entry: { score: number; at: number } | undefined, now: number): number {
  if (!entry || entry.score <= 0) return 0;
  const age = Math.max(0, now - entry.at);
  return entry.score * Math.pow(0.5, age / HALF_LIFE_MS);
}

/** Records one interaction with `exe`, decaying its previous score to `now`. */
export function recordUse(usage: Usage, exe: string, at: number, weight = 1): Usage {
  const key = exe.trim().toLowerCase();
  if (!key) return usage;
  const prev = frecencyScore(usage[key], at);
  const next: Usage = { ...usage, [key]: { score: prev + weight, at } };
  return Object.fromEntries(
    Object.entries(next)
      .sort((a, b) => frecencyScore(b[1], at) - frecencyScore(a[1], at))
      .slice(0, 40),
  );
}

/**
 * The 3 smart unpinned apps to show: when `usage` is provided, ranks by learned
 * frecency (how often + how recently you use each app); otherwise falls back to
 * most recently opened.
 */
export function recentApps(
  apps: LauncherApp[],
  launched: LauncherApp[],
  seen: Seen,
  pins: LauncherApp[],
  usage?: Usage,
  now = Date.now(),
): LauncherApp[] {
  const out: LauncherApp[] = [];
  const skip = (a: LauncherApp) => pins.some((p) => p.key === a.key) || out.some((o) => o.key === a.key);
  if (usage && Object.keys(usage).length > 0) {
    const ranked = new Map<string, { app: LauncherApp; score: number }>();
    const add = (a: LauncherApp, score: number) => {
      const cur = ranked.get(a.key);
      if (!cur || score > cur.score) ranked.set(a.key, { app: a, score });
    };
    for (const [exe, entry] of Object.entries(usage)) {
      const hit = apps.find((a) => sameApp(a.name, exe));
      if (hit) add(hit, frecencyScore(entry, now));
    }
    launched.forEach((a, i) => add(a, (ranked.get(a.key)?.score ?? 0) + 0.5 / (i + 1)));
    for (const [exe] of Object.entries(seen).sort((a, b) => b[1] - a[1])) {
      const hit = apps.find((a) => sameApp(a.name, exe));
      if (hit && !ranked.has(hit.key)) add(hit, 0.25);
    }
    for (const { app } of [...ranked.values()].sort((a, b) => b.score - a.score)) {
      if (out.length >= 3) break;
      if (!skip(app)) out.push(app);
    }
    return out;
  }
  const byTime = Object.entries(seen).sort((a, b) => b[1] - a[1]);
  const candidates = [...launched, ...byTime.map(([exe]) => apps.find((a) => sameApp(a.name, exe))).filter((a): a is LauncherApp => !!a)];
  for (const a of candidates) {
    if (out.length >= 3) break;
    if (!skip(a)) out.push(a);
  }
  return out;
}

/**
 * Apps running in the background: a program of theirs runs, but no window
 * shows (Slack, Discord or Steam in the tray). Matched on the whole name,
 * so system helpers do not show up.
 */
// Windows' own shell and system processes: never "in the background",
// even when an app shares their name (services.exe is not Services).
const SHELL = new Set([
  "explorer", "shellexperiencehost", "startmenuexperiencehost", "searchhost", "services", "system", "svchost", "csrss",
  "lsass", "winlogon", "wininit", "smss", "dwm", "fontdrvhost", "conhost", "taskmgr", "taskhostw", "sihost", "ctfmon",
  "runtimebroker", "dllhost", "spoolsv", "registry", "securityhealthsystray", "searchindexer", "audiodg", "systemsettings",
  "applicationframehost", "textinputhost", "lockapp", "widgets", "phoneexperiencehost",
]);

export function backgroundApps(apps: LauncherApp[], processes: string[], windowExes: string[]): LauncherApp[] {
  // Windows' own shell always runs: never "in the background".
  const running = new Set(processes.map(squash).filter((p) => p.length >= 4 && !SHELL.has(p)));
  return apps
    .filter((a) => {
      const name = squash(a.name);
      // The program's whole name only: "steam" is Steam, never "Steam
      // Support Center"; "system" is no app.
      const hit = [...running].some((p) => p === name || name === squash(ALIASES[p] ?? ""));
      return hit && !windowExes.some((exe) => sameApp(a.name, exe));
    })
    .slice(0, 12);
}

/** Adds an app to the pins (once, at the end), or takes it out. */
export function withPin(names: string[], name: string, keep: boolean): string[] {
  const rest = names.filter((n) => n.trim().toLowerCase() !== name.toLowerCase());
  return keep ? [...rest, name] : rest;
}

const setPins = (change: (names: string[]) => string[]) =>
  updateSettings((s) => ({
    ...s,
    widgets: { ...s.widgets, dockApps: change(s.widgets.dockApps) },
  })).catch(() => {});

/** Lightweight clock for the Dock's right end, like Windows' taskbar. */
function useDockClock(): { time: string; date: string } {
  const fmt = () => {
    const now = new Date();
    return {
      time: now.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" }),
      date: now.toLocaleDateString([], { weekday: "short", month: "short", day: "numeric" }),
    };
  };
  const [clock, setClock] = useState(fmt);
  useEffect(() => {
    const timer = setInterval(() => setClock(fmt()), 15_000);
    return () => clearInterval(timer);
  }, []);
  return clock;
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
  /** What the settings keep for it (an app's name or a program's path). */
  pinName: string | null;
  /** A program kept by its path (dropped on the Dock). */
  path?: string;
  windows: DockWindow[];
}

function Icon({
  tile,
  bouncing,
  pointer,
  onOpen,
  onNewWindow,
  onHover,
  onMenu,
  onDrag,
  base,
}: {
  tile: Tile;
  base: number;
  bouncing: boolean;
  pointer: MotionValue<number>;
  onOpen: (tile: Tile) => void;
  onNewWindow: (tile: Tile) => void;
  onHover: (tile: Tile | null, el: HTMLElement | null) => void;
  onMenu: (tile: Tile, el: HTMLElement) => void;
  onDrag: (on: boolean) => void;
}) {
  const ref = useRef<HTMLButtonElement>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => setFailed(false), [tile.icon]);
  const [leaving, setLeaving] = useState(false);
  const drag = useRef<{ y: number; moved: boolean } | null>(null);
  const lift = useMotionValue(0);
  const running = tile.windows.length > 0;
  const active = tile.windows.some((w) => w.active);
  // Magnification: the icon's size follows the pointer's distance.
  const baseRef = useRef(base);
  baseRef.current = base;
  const target = useTransform(pointer, (x) => {
    const base = baseRef.current;
    const r = ref.current?.getBoundingClientRect();
    if (!r || !Number.isFinite(x)) return base;
    const t = Math.max(0, 1 - Math.abs(x - (r.left + r.width / 2)) / REACH);
    const peak = Math.round(base * (PEAK / BASE));
    return base + (peak - base) * (0.5 - 0.5 * Math.cos(Math.PI * t));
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
    if (d?.moved && lift.get() < -56 && tile.pinName) {
      const name = tile.pinName;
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
      animate={leaving ? { opacity: 0, scale: 0.3 } : { opacity: 1, scale: 1 }}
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
      onAuxClick={(e) => {
        if (e.button === 1) {
          e.preventDefault();
          onNewWindow(tile);
        }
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
        transition={
          bouncing
            ? {
                y: {
                  duration: 0.34,
                  repeat: Infinity,
                  repeatType: "reverse",
                  ease: "easeOut",
                },
              }
            : spring
        }
      >
        {failed || !tile.icon ? (
          <span className="dock-letter">{tile.name.slice(0, 1).toUpperCase()}</span>
        ) : (
          <img src={hd(tile.icon)} alt="" draggable={false} decoding="async" onError={() => setFailed(true)} />
        )}
      </motion.span>
      {running && (
        <motion.span
          className={`dock-dot${tile.windows.length > 1 ? " dock-dot--multi" : ""}`}
          initial={{ opacity: 0, scale: 0 }}
          animate={{ opacity: 1, scale: 1 }}
        />
      )}
    </motion.button>
  );
}

export function Dock() {
  const settings = useSettings();
  const names = settings.widgets.dockApps;
  const theme = settings.widgets.dockTheme;
  const [apps, setApps] = useState<LauncherApp[]>([]);
  const windows = useWindows();
  const clock = useDockClock();
  // The app under the pointer, and where its window list goes.
  const [hover, setHover] = useState<{ key: string; x: number } | null>(null);
  const [menu, setMenu] = useState<{ key: string; x: number } | null>(null);
  // The ^ list: apps running in the background, read when it opens.
  const [tray, setTray] = useState<{ x: number; apps: LauncherApp[] } | null>(null);
  const hideTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const popRef = useRef<HTMLDivElement>(null);
  const [bouncing, setBouncing] = useState<Record<string, number>>({});
  const dockRef = useRef<HTMLDivElement>(null);
  const lastRegion = useRef("");
  const pointer = useMotionValue(Infinity);
  // While the pointer is on the Dock, the region opens above it for the
  // magnified icons.
  const [hot, setHotNow] = useState(false);
  // Auto-hide, as on a Mac: the Dock leaves a moment after the pointer
  // does, and comes back when it touches the screen's bottom edge.
  const leaveTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  // `hot`: the pointer is on the Dock now. `recent`: it was, within the
  // last minute; only that keeps an auto-hiding Dock up.
  // Shown at start, then hidden after a minute unused.
  const [recentUse, setRecentUse] = useState(true);
  useEffect(() => {
    leaveTimer.current = setTimeout(() => setRecentUse(false), IDLE_HIDE_MS);
    return () => clearTimeout(leaveTimer.current);
  }, []);
  const setHot = (on: boolean) => {
    clearTimeout(leaveTimer.current);
    setHotNow(on);
    if (on) setRecentUse(true);
    else leaveTimer.current = setTimeout(() => setRecentUse(false), IDLE_HIDE_MS);
  };
  // While a pinned icon is dragged up, the whole room above takes the pointer.
  const [dragging, setDragging] = useState(false);
  const [launched, setLaunched] = useState<LauncherApp[]>([]);
  const [seen, setSeen] = useState<Seen>(loadSeen);
  const [usage, setUsage] = useState<Usage>(loadUsage);
  const lastExes = useRef<string[] | null>(null);
  const lastActiveExe = useRef<string>("");
  // Smart dodge: hide smoothly whenever a window overlaps the bottom Dock strip
  // (maximized or dragged down), and stay permanently visible on the Desktop.
  const [overlapped, setOverlapped] = useState(false);
  useEffect(() => {
    let live = true;
    const check = () => {
      if (document.hidden) return;
      invoke<boolean>("dock_overlapped")
        .then((v) => {
          if (live) setOverlapped(v);
        })
        .catch(() => {});
    };
    check();
    const timer = setInterval(check, 450);
    return () => {
      live = false;
      clearInterval(timer);
    };
  }, [windows]);
  // Icons of the programs kept by their path.
  const [pathIcons, setPathIcons] = useState<Record<string, string>>({});
  const asked = useRef(new Set<string>());
  useEffect(() => {
    for (const name of names) {
      if (!isPath(name) || asked.current.has(name)) continue;
      asked.current.add(name);
      invoke<string>("dock_path_icon", { path: name })
        .then((icon) => setPathIcons((m) => ({ ...m, [name]: icon })))
        .catch(() => setPathIcons((m) => ({ ...m, [name]: "" })));
    }
  }, [names]);
  // Any app dropped on the Dock is kept there: by its Start menu name when
  // it has one (a shortcut named like it), else by its path.
  const [dropping, setDropping] = useState(false);
  // Out of the way while a full-screen app (a game, a film) is in front.
  const [away, setAway] = useState(false);
  useEffect(() => {
    invoke<boolean>("get_fullscreen")
      .then(setAway)
      .catch(() => {});
    const stop = listen<boolean>("system://fullscreen", (e) => setAway(e.payload));
    return () => {
      stop.then((f) => f()).catch(() => {});
    };
  }, []);
  const appsRef = useRef(apps);
  appsRef.current = apps;
  useEffect(() => {
    const stop = getCurrentWebview().onDragDropEvent((e) => {
      const p = e.payload;
      if (p.type === "enter" || p.type === "over") setDropping(true);
      else if (p.type === "leave") setDropping(false);
      else if (p.type === "drop") {
        setDropping(false);
        const wanted = p.paths.filter((x) => /\.(exe|lnk|url|appref-ms)$/i.test(x)).slice(0, 8);
        if (wanted.length === 0) return;
        setPins((n) => {
          let next = n;
          for (const path of wanted) {
            const named = appsRef.current.find((a) => a.name.toLowerCase() === stemOf(path).toLowerCase());
            next = withPin(next, named ? named.name : path, true);
          }
          return next;
        });
      }
    });
    return () => {
      stop.then((f) => f()).catch(() => {});
    };
  }, []);

  useEffect(() => {
    getLauncherApps()
      .then(setApps)
      .catch(() => {});
  }, []);
  // The dock draws its own frosted pill: no glass layer under it.
  useGlassShape(false, ".dock");
  useEffect(() => {
    document.documentElement.dataset.islandTheme = theme;
  }, [theme]);
  // Programs that open are remembered (when they opened), and the
  // launcher's recent list read again, whenever the open windows change.
  useEffect(() => {
    getLauncherRecent()
      .then(setLaunched)
      .catch(() => {});
    const exes = [...new Set(windows.map((w) => w.exe).filter(Boolean))];
    // The first list after a start: open already, not newly opened.
    const before = lastExes.current ?? exes;
    lastExes.current = exes;
    if (exes.length === 0) return;
    const activeExe = windows.find((w) => w.active)?.exe ?? "";
    if (activeExe && activeExe !== lastActiveExe.current) {
      lastActiveExe.current = activeExe;
      setUsage((prev) => {
        const next = recordUse(prev, activeExe, Date.now(), 1);
        try {
          localStorage.setItem(USAGE_KEY, JSON.stringify(next));
        } catch {
          /* storage blocked */
        }
        return next;
      });
    }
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
    const out: Tile[] = [];
    for (const name of names) {
      if (out.length >= 16) break;
      if (isPath(name)) {
        const stem = stemOf(name);
        const own = windows.filter((w) => !used.has(w.id) && sameApp(stem, w.exe));
        own.forEach((w) => used.add(w.id));
        out.push({
          key: `path:${name}`,
          name: stem,
          icon: pathIcons[name] ?? "",
          app: null,
          isPinned: true,
          pinName: name,
          path: name,
          windows: own,
        });
        continue;
      }
      const p = pins.find((a) => a.name.toLowerCase() === name.trim().toLowerCase()) ?? pins.find((a) => a.name.toLowerCase().startsWith(name.trim().toLowerCase()));
      if (p && !out.some((t) => t.app?.key === p.key))
        out.push({
          key: `pin:${p.key}`,
          name: p.name,
          icon: p.icon,
          app: p,
          isPinned: true,
          pinName: name,
          windows: claim(p),
        });
    }
    const recent: Tile[] = recentApps(apps, launched, seen, pins, usage)
      .filter((a) => !names.some((n) => isPath(n) && sameApp(stemOf(n), squash(a.name))))
      .map((a) => ({
        key: `recent:${a.key}`,
        name: a.name,
        icon: a.icon,
        app: a,
        isPinned: false,
        pinName: null,
        windows: claim(a),
      }));
    const rest = new Map<string, Tile>();
    for (const w of windows) {
      if (used.has(w.id)) continue;
      const app = apps.find((a) => sameApp(a.name, w.exe)) ?? null;
      const t = rest.get(w.app) ?? {
        key: `run:${w.app}`,
        name: app?.name ?? w.exe,
        icon: app?.icon ?? w.icon,
        app,
        isPinned: false,
        pinName: null,
        windows: [],
      };
      t.windows.push(w);
      rest.set(w.app, t);
    }
    return { pins: out, running: [...rest.values()].slice(0, 12), recent };
  }, [apps, names, windows, launched, seen, usage, pathIcons]);
  // Parked: hidden and done sliding. Only then does the click area shrink
  // to the edge, so the slide is never cut off.
  const [parked, setParked] = useState(false);
  // Smart auto-hide: only tuck away when an app window actually overlaps the Dock
  // (never hide on the empty Desktop where it isn't in the way).
  const autoHide = (settings.widgets.dockAutoHide || settings.widgets.hideTaskbar) && overlapped;
  const shown = !away && (!autoHide || hot || recentUse || !!hover || !!menu || !!tray || dragging || dropping);
  const base = fitSize(tiles.pins.length + tiles.running.length + tiles.recent.length, ROOM, SIZES[settings.widgets.dockSize] ?? BASE);
  // A new size at rest: the pointer value is touched so every icon
  // measures again and springs to it.
  useEffect(() => {
    if (hot) return;
    pointer.set(Number.NEGATIVE_INFINITY);
    pointer.set(Infinity);
  }, [base, hot, pointer]);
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
      // The pill's resting place (its layout, not the slide in progress):
      // the region is right from the first frame of the slide up.
      const pill = { left: el.offsetLeft - el.offsetWidth / 2, top: el.offsetTop, width: el.offsetWidth, height: el.offsetHeight };
      const radius = parseFloat(getComputedStyle(el).borderTopLeftRadius) || 0;
      if (away) {
        // Hidden: nothing of the Dock takes a click.
        if (lastRegion.current !== "away") {
          lastRegion.current = "away";
          invoke("dock_region", { rects: [] }).catch(() => {});
        }
        return;
      }
      if (!shown && parked) {
        // Hidden below the edge: a thin strip on the edge brings it back.
        const w = el.offsetWidth;
        const strip = [[window.innerWidth / 2 - w / 2, window.innerHeight - 3, w, 3, 0]];
        const key = `strip:${Math.round(w)}`;
        if (key !== lastRegion.current) {
          lastRegion.current = key;
          invoke("dock_region", { rects: strip }).catch(() => {});
        }
        return;
      }
      // Pad the Win32 region by 8 px around the pill so GDI's 1-bit rounded
      // mask never chops through WebView2's antialiased border or drop shadow.
      const pad = 8;
      const rects: number[][] = [[pill.left - pad, pill.top - pad, pill.width + pad * 2, pill.height + pad * 2, radius + pad]];
      // The edge under it stays live, so resting there keeps it up.
      if (autoHide) rects.push([pill.left - pad, window.innerHeight - 3, pill.width + pad * 2, 3, 0]);
      if (dragging) rects.push([pill.left - pad, 0, pill.width + pad * 2, pill.top + radius, 0]);
      else if (hot) rects.push([pill.left - pad, pill.top - LIFT, pill.width + pad * 2, LIFT + radius, 0]);
      const pop = popRef.current;
      const at = tray ?? menu ?? hover;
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
  }, [hover, menu, tray, hot, dragging, away, shown, parked, autoHide]);

  const hovered = !menu && !tray && hover ? all.find((t) => t.key === hover.key) : undefined;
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
    const name = keep ? (tile.app?.name ?? tile.path) : tile.pinName;
    if (name) setPins((n) => withPin(n, name, keep));
    setMenu(null);
  };

  const launchNew = (tile: Tile) => {
    setMenu(null);
    if (!tile.app && !tile.path) return;
    const key = tile.key;
    setBouncing((b) => ({ ...b, [key]: Date.now() }));
    if (tile.app) launchApp(tile.app.key).catch(() => {});
    else invoke("dock_open_path", { path: tile.path }).catch(() => {});
  };

  const open = (tile: Tile) => {
    setMenu(null);
    if (tile.windows.length > 0) {
      // In front already: the next of its windows, or minimize the only one.
      const i = tile.windows.findIndex((w) => w.active);
      const target = i >= 0 && tile.windows.length > 1 ? tile.windows[(i + 1) % tile.windows.length] : tile.windows[0];
      invoke("dock_focus", { id: target.id }).catch(() => {});
    } else {
      launchNew(tile);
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
      transition={{
        opacity: { duration: 0.16, delay: 0.06 },
        y: { type: "spring", stiffness: 600, damping: 38, delay: 0.06 },
      }}
      onMouseEnter={() => clearTimeout(hideTimer.current)}
      onMouseLeave={() => (tray ? setTray(null) : menu ? setMenu(null) : onHover(null, null))}
    >
      {body}
    </motion.div>
  );

  let list: ReactNode = null;
  if (tray) {
    list = popover(
      "tray",
      tray.x,
      <>
        <div className="dock-pop-head">Running in the background</div>
        {tray.apps.length === 0 ? (
          <div className="dock-pop-empty">Nothing else is running.</div>
        ) : (
          tray.apps.map((a) => (
            <button
              key={a.key}
              className="dock-pop-row"
              onClick={() => {
                launchApp(a.key).catch(() => {});
                setTray(null);
              }}
            >
              <img src={hd(a.icon)} alt="" draggable={false} />
              <span>{a.name}</span>
            </button>
          ))
        )}
        <button
          className="dock-pop-row dock-pop-more"
          onClick={() => {
            setTray(null);
            invoke("dock_tray").catch(() => {});
          }}
        >
          <span>All tray icons…</span>
        </button>
      </>,
    );
  } else if (menuTile && menu) {
    list = popover(
      `menu:${menuTile.key}`,
      menu.x,
      <>
        <div className="dock-pop-head">{menuTile.name}</div>
        <button className="dock-pop-row" onClick={() => open(menuTile)}>
          <span>{menuTile.windows.length > 0 ? "Show" : "Open"}</span>
        </button>
        {menuTile.windows.length > 0 && (menuTile.app || menuTile.path) && (
          <button className="dock-pop-row" onClick={() => launchNew(menuTile)}>
            <span>New window</span>
          </button>
        )}
        {menuTile.windows.length > 0 && (
          <button
            className="dock-pop-row"
            onClick={() => {
              menuTile.windows.forEach((w) => invoke("dock_minimize_window", { id: w.id }).catch(() => {}));
              setMenu(null);
            }}
          >
            <span>Minimize</span>
          </button>
        )}
        {(menuTile.app || menuTile.pinName) && (
          <button className="dock-pop-row" onClick={() => pin(menuTile, !menuTile.isPinned)}>
            <span>{menuTile.isPinned ? "Remove from Dock" : "Keep in Dock"}</span>
          </button>
        )}
        {menuTile.windows.length > 0 && (
          <button
            className="dock-pop-row dock-pop-row--danger"
            onClick={() => {
              menuTile.windows.forEach((w) => invoke("dock_close_window", { id: w.id }).catch(() => {}));
              setMenu(null);
            }}
          >
            <span>{menuTile.windows.length > 1 ? `Close all (${menuTile.windows.length})` : "Close window"}</span>
          </button>
        )}
      </>,
    );
  } else if (hovered && hover) {
    list = popover(
      hovered.key,
      hover.x,
      <>
        <div className="dock-pop-title">
          <span className={hovered.windows.length === 0 ? "dock-pop-name" : "dock-pop-head"}>{hovered.name}</span>
          {(hovered.app || hovered.pinName) && (
            // One click keeps a running app in the Dock for good, or takes it out.
            <button className="dock-pop-pin" onClick={() => pin(hovered, !hovered.isPinned)} title={hovered.isPinned ? "Remove from Dock" : "Keep in Dock"}>
              {hovered.isPinned ? "Unpin" : "Pin"}
            </button>
          )}
        </div>
        {hovered.windows.slice(0, 8).map((w) => (
          <div key={w.id} className={`dock-pop-win ${w.active ? "dock-pop-row--on" : ""}`}>
            <button
              className="dock-pop-row dock-pop-win-btn"
              onClick={() => {
                invoke("dock_focus", { id: w.id }).catch(() => {});
                setHover(null);
              }}
            >
              <img src={hd(w.icon)} alt="" draggable={false} />
              <span>{w.title || hovered.name}</span>
            </button>
            <button
              className="dock-pop-close"
              title="Close window"
              aria-label="Close window"
              onClick={(e) => {
                e.stopPropagation();
                invoke("dock_close_window", { id: w.id }).catch(() => {});
              }}
            >
              ✕
            </button>
          </div>
        ))}
      </>,
    );
  }

  const icon = (t: Tile) => <Icon key={t.key} tile={t} bouncing={t.key in bouncing} pointer={pointer} onOpen={open} onNewWindow={launchNew} onHover={onHover} onMenu={onMenu} onDrag={setDragging} base={base} />;

  return (
    <>
      {list}
      {!away && autoHide && (
        // The screen's bottom edge: touching it brings the Dock up and keeps
        // it there while the pointer rests on it.
        <div className="dock-trigger" onMouseEnter={() => setHot(true)} onMouseLeave={() => setHot(false)} onDragEnter={() => setHot(true)} />
      )}
      <motion.div
        ref={dockRef}
        className={`dock ${dropping ? "dock--drop" : ""}`}
        // Centered by motion itself: its y animation owns the transform.
        style={{ x: "-50%", ["--icon" as string]: `${base}px` }}
        initial={{ opacity: 0 }}
        animate={away ? { opacity: 0, y: 120 } : shown ? { opacity: 1, y: 0 } : { opacity: 1, y: base + 80 }}
        // As on a Mac: a smooth ease out of sight, and back a little quicker.
        transition={shown ? { duration: 0.32, ease: [0.22, 1, 0.36, 1] } : { duration: 0.42, ease: [0.4, 0, 0.2, 1] }}
        onAnimationStart={() => setParked(false)}
        onAnimationComplete={() => setParked(!shown)}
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
        <motion.button className="dock-start dock-start--tile" title="Start" whileTap={{ scale: 0.9 }} transition={spring} onClick={() => invoke("dock_start_menu").catch(() => {})}>
          <svg width="24" height="24" viewBox="0 0 24 24" aria-hidden="true">
            <path fill="currentColor" d="M3.5 3.5h7.8v7.8H3.5zM12.7 3.5h7.8v7.8h-7.8zM3.5 12.7h7.8v7.8H3.5zM12.7 12.7h7.8v7.8h-7.8z" />
          </svg>
        </motion.button>
        <span className="dock-sep" />
        <div className="dock-apps" style={{ height: base }}>
          <AnimatePresence initial={false}>{tiles.pins.map(icon)}</AnimatePresence>
          {tiles.running.length > 0 && <span className="dock-sep" />}
          {tiles.running.map(icon)}
          {tiles.recent.length > 0 && <span className="dock-sep" title="Recent" />}
          <AnimatePresence initial={false}>{tiles.recent.map(icon)}</AnimatePresence>
        </div>
        <div className="dock-end">
          <motion.button
            className="dock-start dock-tray dock-quick"
            title="Quick Settings · scroll to change volume · right-click to mute"
            aria-label="Quick Settings"
            whileTap={{ scale: 0.9 }}
            transition={spring}
            onClick={() => invoke("dock_quick_settings").catch(() => {})}
            onWheel={(e) => {
              e.preventDefault();
              invoke("dock_volume_step", { delta: e.deltaY < 0 ? 4 : -4 }).catch(() => {});
            }}
            onContextMenu={(e) => {
              e.preventDefault();
              e.stopPropagation();
              invoke("dock_toggle_mute").catch(() => {});
            }}
          >
            <svg width="18" height="18" viewBox="0 0 24 24" aria-hidden="true">
              <path fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" d="M2.5 9a14 14 0 0 1 19 0M5.5 12.5a9.5 9.5 0 0 1 13 0M8.6 15.9a5 5 0 0 1 6.8 0" />
              <circle cx="12" cy="19" r="1.4" fill="currentColor" />
            </svg>
          </motion.button>
          <motion.button
            className="dock-start dock-tray"
            title="Apps running in the background"
            aria-label="Apps running in the background"
            whileTap={{ scale: 0.9 }}
            transition={spring}
            onClick={(e) => {
              if (tray) return setTray(null);
              const r = e.currentTarget.getBoundingClientRect();
              const x = Math.min(window.innerWidth - 130, r.left + r.width / 2);
              invoke<string[]>("dock_processes")
                .then((procs) => {
                  setTray({
                    x,
                    apps: backgroundApps(
                      apps,
                      procs,
                      windows.map((w) => w.exe),
                    ),
                  });
                  // Closes unless the pointer reaches it.
                  clearTimeout(hideTimer.current);
                  hideTimer.current = setTimeout(() => setTray(null), 1500);
                })
                .catch(() => {});
            }}
          >
            <svg width="16" height="16" viewBox="0 0 24 24" aria-hidden="true">
              <path fill="none" stroke="currentColor" strokeWidth="2.4" strokeLinecap="round" strokeLinejoin="round" d="M6 15l6-6 6 6" />
            </svg>
          </motion.button>
          <button
            className="dock-clock"
            title={`${clock.date} · click for Quick Settings`}
            onClick={() => invoke("dock_quick_settings").catch(() => {})}
          >
            <span className="dock-clock-time">{clock.time}</span>
            <span className="dock-clock-date">{clock.date}</span>
          </button>
          <button
            className="dock-desktop"
            title="Show desktop (Win+D)"
            aria-label="Show desktop"
            onClick={() => invoke("dock_show_desktop").catch(() => {})}
          />
        </div>
      </motion.div>
    </>
  );
}
