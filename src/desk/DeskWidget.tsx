/**
 * A desktop widget, as on a Mac: one card in liquid glass (Windows blurs
 * the wallpaper behind it, drawn under the page), dragged anywhere, kept
 * where it was left. Updates are rare and skipped while the desktop is
 * covered: the clock on the minute, the load every 3 s, the weather every
 * half hour; the calendar and the music come as events.
 */
import { useEffect, useLayoutEffect, useRef, useState, type JSX } from "react";
import { motion } from "motion/react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useSettings } from "../settings/store";
import { getWidgetStats, weatherAt, weatherGlyph, type Weather } from "../ipc/widgets";
import type { GameStats } from "../ipc/game";
import { getCalendarEvents, onCalendarEvents, type CalendarEvent } from "../ipc/calendar";
import { getMedia, onMedia, playPause, next, previous, type MediaState } from "../ipc/media";
import { loadTodos, saveTodos, type Todo } from "../modules/widgets/todos";
import { zoneTime } from "../modules/widgets/WidgetsView";
import "./desk.css";

const spring = { type: "spring", stiffness: 420, damping: 34 } as const;

const covered = () => (document.hidden ? Promise.resolve(true) : invoke<boolean>("desk_covered").catch(() => false));

/** Calls `fn` now and every `ms`, skipped while nobody can see the widget. */
function useTick(fn: () => void, ms: number) {
  const saved = useRef(fn);
  saved.current = fn;
  useEffect(() => {
    saved.current();
    const timer = setInterval(() => {
      void covered().then((c) => {
        if (!c) saved.current();
      });
    }, ms);
    return () => clearInterval(timer);
  }, [ms]);
}

function useMinute(): Date {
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
  return now;
}

function Clock() {
  const now = useMinute();
  const zones = useSettings().widgets.clocks;
  const shown = zones
    .map((z) => zoneTime(z, now))
    .filter((z): z is NonNullable<typeof z> => z !== null)
    .slice(0, 2);
  return (
    <div className="dw-clock">
      <span className="dw-label">{now.toLocaleDateString([], { weekday: "long" })}</span>
      <span className="dw-huge">{now.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}</span>
      <span className="dw-sub">{now.toLocaleDateString([], { month: "long", day: "numeric" })}</span>
      {shown.length > 0 && (
        <div className="dw-zones">
          {shown.map((z) => (
            <span key={z.city} className="dw-zone">
              <b>{z.time}</b> {z.city}
            </span>
          ))}
        </div>
      )}
    </div>
  );
}

function WeatherCard() {
  const city = useSettings().widgets.city;
  const [weather, setWeather] = useState<Weather | null>(null);
  const lat = city?.lat;
  const lon = city?.lon;
  useEffect(() => {
    if (lat === undefined || lon === undefined) return;
    const load = () => weatherAt(lat, lon).then(setWeather).catch(() => {});
    load();
    const timer = setInterval(() => {
      void covered().then((c) => {
        if (!c) load();
      });
    }, 30 * 60_000);
    return () => clearInterval(timer);
  }, [lat, lon]);
  if (!city) return <span className="dw-hint">Choose a city in the Hub to see the weather.</span>;
  return (
    <div className="dw-weather">
      <span className="dw-label">{city.name}</span>
      <span className="dw-huge">{weather ? `${Math.round(weather.temp)}°` : "–"}</span>
      <span className="dw-glyph" aria-hidden="true">
        {weather ? weatherGlyph(weather.code, weather.day) : ""}
      </span>
      <span className="dw-sub">{weather ? `H:${Math.round(weather.high)}°  L:${Math.round(weather.low)}°` : ""}</span>
    </div>
  );
}

function Ring({ label, value }: { label: string; value: number | null }) {
  const v = Math.max(0, Math.min(100, value ?? 0));
  const c = 2 * Math.PI * 22;
  return (
    <div className="dw-ring">
      <svg viewBox="0 0 52 52" width="52" height="52" aria-hidden="true">
        <circle cx="26" cy="26" r="22" className="dw-ring-track" />
        <motion.circle cx="26" cy="26" r="22" className="dw-ring-fill" strokeDasharray={c} initial={false} animate={{ strokeDashoffset: c * (1 - v / 100) }} transition={spring} />
      </svg>
      <span className="dw-ring-num">{value ?? "–"}</span>
      <span className="dw-ring-label">{label}</span>
    </div>
  );
}

function Stats() {
  const [s, setS] = useState<GameStats | null>(null);
  useTick(() => {
    getWidgetStats().then(setS).catch(() => {});
  }, 3000);
  return (
    <div className="dw-stats">
      <Ring label="CPU" value={s?.cpu ?? null} />
      <Ring label="RAM" value={s?.ram ?? null} />
      <Ring label="GPU" value={s?.gpu ?? null} />
      <Ring label="VRAM" value={s?.vram ?? null} />
    </div>
  );
}

/** The days of a month as a Monday-first grid: 0 for the blanks before the 1st. */
export function monthCells(year: number, month: number): number[] {
  const lead = (new Date(year, month, 1).getDay() + 6) % 7;
  const days = new Date(year, month + 1, 0).getDate();
  return [...Array<number>(lead).fill(0), ...Array.from({ length: days }, (_, i) => i + 1)];
}

function Calendar() {
  const now = useMinute();
  const [events, setEvents] = useState<CalendarEvent[]>([]);
  useEffect(() => {
    getCalendarEvents().then(setEvents).catch(() => {});
    const stop = onCalendarEvents(setEvents);
    return () => {
      stop.then((f) => f()).catch(() => {});
    };
  }, []);
  const endOfDay = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1).getTime();
  const upcoming = events
    .filter((e) => e.end > now.getTime() && e.start < endOfDay)
    .sort((a, b) => a.start - b.start)
    .slice(0, 3);
  const cells = monthCells(now.getFullYear(), now.getMonth());
  return (
    <div className="dw-cal">
      <div className="dw-cal-events">
        <span className="dw-label dw-red">{now.toLocaleDateString([], { weekday: "long" })}</span>
        <span className="dw-cal-day">{now.getDate()}</span>
        {upcoming.length === 0 ? (
          <span className="dw-sub">No more events today</span>
        ) : (
          upcoming.map((e) => (
            <div key={e.id} className="dw-event">
              <span className="dw-event-title">{e.title}</span>
              <span className="dw-event-time">{e.allDay ? "All day" : new Date(e.start).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}</span>
            </div>
          ))
        )}
      </div>
      <div className="dw-cal-grid">
        <span className="dw-label dw-red dw-cal-month">{now.toLocaleDateString([], { month: "long" })}</span>
        {["M", "T", "W", "T", "F", "S", "S"].map((d, i) => (
          <span key={`h${i}`} className="dw-cal-head">
            {d}
          </span>
        ))}
        {cells.map((d, i) => (
          <span key={i} className={`dw-cal-cell ${d === now.getDate() ? "dw-cal-cell--today" : ""}`}>
            {d || ""}
          </span>
        ))}
      </div>
    </div>
  );
}

function Todos() {
  const [todos, setTodos] = useState<Todo[]>(loadTodos);
  const [text, setText] = useState("");
  // The island's Widgets tab may change the list too.
  useEffect(() => {
    const sync = (e: StorageEvent) => {
      if (e.key === "widgets.todos") setTodos(loadTodos());
    };
    window.addEventListener("storage", sync);
    return () => window.removeEventListener("storage", sync);
  }, []);
  const save = (next: Todo[]) => {
    setTodos(next);
    saveTodos(next);
  };
  const left = todos.filter((t) => !t.done).length;
  return (
    <div className="dw-todos">
      <div className="dw-todos-head">
        <span className="dw-label dw-orange">Reminders</span>
        <span className="dw-todos-count">{left}</span>
      </div>
      <div className="dw-todos-list">
        {todos.slice(0, 4).map((t) => (
          <button key={t.id} className={`dw-todo ${t.done ? "dw-todo--done" : ""}`} onClick={() => save(todos.map((x) => (x.id === t.id ? { ...x, done: !x.done } : x)))}>
            <span className="dw-check" />
            <span className="dw-todo-text">{t.text}</span>
          </button>
        ))}
      </div>
      <form
        className="dw-add"
        onSubmit={(e) => {
          e.preventDefault();
          const v = text.trim();
          if (!v) return;
          save([...todos, { id: Date.now(), text: v, done: false }].slice(-30));
          setText("");
        }}
      >
        <input value={text} placeholder="New reminder" onChange={(e) => setText(e.target.value)} />
      </form>
    </div>
  );
}

function Media() {
  const [m, setM] = useState<MediaState | null>(null);
  useEffect(() => {
    getMedia().then(setM).catch(() => {});
    const stop = onMedia(setM);
    return () => {
      stop.then((f) => f()).catch(() => {});
    };
  }, []);
  if (!m) return <span className="dw-hint">Nothing playing</span>;
  return (
    <div className="dw-media">
      {m.artwork ? <img className="dw-art" src={m.artwork} alt="" draggable={false} /> : <span className="dw-art dw-art--empty">♪</span>}
      <div className="dw-media-col">
        <span className="dw-label">Now Playing</span>
        <span className="dw-media-title">{m.title || "Unknown"}</span>
        <span className="dw-sub dw-ellipsis">{m.artist}</span>
        <div className="dw-media-controls">
          <motion.button whileTap={{ scale: 0.85 }} disabled={!m.canPrevious} onClick={() => previous().catch(() => {})} aria-label="Previous">
            <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true">
              <path fill="currentColor" d="M6 5h2v14H6zM20 5v14l-11-7z" />
            </svg>
          </motion.button>
          <motion.button whileTap={{ scale: 0.85 }} className="dw-play" onClick={() => playPause().catch(() => {})} aria-label="Play or pause">
            <svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true">
              <path fill="currentColor" d={m.playing ? "M6 4h4v16H6zM14 4h4v16h-4z" : "M7 4v16l13-8z"} />
            </svg>
          </motion.button>
          <motion.button whileTap={{ scale: 0.85 }} disabled={!m.canNext} onClick={() => next().catch(() => {})} aria-label="Next">
            <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true">
              <path fill="currentColor" d="M16 5h2v14h-2zM4 5v14l11-7z" />
            </svg>
          </motion.button>
        </div>
      </div>
    </div>
  );
}

const BODIES: Record<string, () => JSX.Element> = { clock: Clock, weather: WeatherCard, stats: Stats, calendar: Calendar, todos: Todos, media: Media };

export function DeskWidget({ kind }: { kind: string }) {
  const card = useRef<HTMLDivElement>(null);
  const Body = BODIES[kind] ?? Clock;

  // The glass under the card, from its layout size (not its entrance scale).
  useLayoutEffect(() => {
    const el = card.current;
    if (!el) return;
    const send = () => {
      const radius = parseFloat(getComputedStyle(el).borderTopLeftRadius) || 0;
      invoke("desk_glass", { x: el.offsetLeft, y: el.offsetTop, width: el.offsetWidth, height: el.offsetHeight, radius }).catch(() => {});
    };
    send();
    const observer = new ResizeObserver(send);
    observer.observe(el);
    // Another screen's scale: the same CSS size, new physical pixels.
    const stop = getCurrentWindow().onScaleChanged(send);
    return () => {
      observer.disconnect();
      stop.then((f) => f()).catch(() => {});
    };
  }, []);

  // Dragged anywhere on the card; its place is kept once it settles.
  const dragging = useRef(false);
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout>;
    // Only a move the user made by dragging is kept.
    const stop = getCurrentWindow().onMoved(() => {
      if (!dragging.current) return;
      clearTimeout(timer);
      timer = setTimeout(() => {
        dragging.current = false;
        invoke("desk_moved").catch(() => {});
      }, 500);
    });
    return () => {
      clearTimeout(timer);
      stop.then((f) => f()).catch(() => {});
    };
  }, []);

  return (
    <motion.div
      ref={card}
      className={`dw dw--${kind}`}
      initial={{ opacity: 0 }}
      animate={{ opacity: 1 }}
      transition={{ duration: 0.35 }}
      onMouseDown={(e) => {
        const target = e.target as HTMLElement;
        if (e.button === 0 && !target.closest("button, input")) {
          dragging.current = true;
          getCurrentWindow().startDragging().catch(() => {});
        }
      }}
    >
      <Body />
    </motion.div>
  );
}
