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
import { getHistory, type CompanionDay } from "../ipc/companion";
import { formatSpan } from "../modules/companion/format";
import { dateKey, DEFAULT_GOAL_HOURS, formatMinuteOfDay, weekReview } from "../modules/companion/week";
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

function FocusWeek() {
  const [history, setHistory] = useState<CompanionDay[]>([]);
  const [mode, setMode] = useState<"week" | "apps" | "rhythm">("week");
  const [selected, setSelected] = useState<string | null>(null);
  const [goalHours, setGoalHours] = useState<number>(() => {
    try {
      const n = Number(localStorage.getItem("companion.goalHours"));
      return [2, 3, 4, 6].includes(n) ? n : DEFAULT_GOAL_HOURS;
    } catch {
      return DEFAULT_GOAL_HOURS;
    }
  });
  // Live actionable Pomodoro / Break sprint right on the Desktop widget!
  const [sprint, setSprint] = useState<{ kind: "focus" | "break"; endsAt: number; totalSec: number } | null>(null);
  const [leftSec, setLeftSec] = useState(0);

  useEffect(() => {
    if (!sprint) {
      setLeftSec(0);
      return;
    }
    const tick = () => {
      const rem = Math.max(0, Math.ceil((sprint.endsAt - Date.now()) / 1000));
      setLeftSec(rem);
      if (rem === 0) setSprint(null);
    };
    tick();
    const id = setInterval(tick, 1000);
    return () => clearInterval(id);
  }, [sprint]);

  const toggleSprint = (kind: "focus" | "break", mins: number) => {
    setSprint((cur) => (cur?.kind === kind ? null : { kind, endsAt: Date.now() + mins * 60_000, totalSec: mins * 60 }));
  };

  // Zero CPU while desktop is covered; refreshes once a minute when visible.
  useTick(() => {
    getHistory(60)
      .then(setHistory)
      .catch(() => {});
  }, 60_000);

  const goalMs = goalHours * 3_600_000;
  const review = weekReview(history, new Date(), 0, goalMs);
  const todayKey = dateKey(new Date());
  const todayDay = review.days.find((d) => d.date === todayKey) ?? review.days[review.days.length - 1];
  const day = selected ? review.days.find((d) => d.date === selected) ?? null : null;
  const focusMs = day ? day.focusMs : todayDay?.focusMs ?? 0;
  const goalPct = Math.min(100, Math.round((focusMs / Math.max(1, goalMs)) * 100));
  const remMs = Math.max(0, goalMs - focusMs);

  const maxMs = Math.max(...review.days.map((d) => d.focusMs), goalMs);
  const activeHours = day ? day.hours : review.hours;
  const maxHr = Math.max(...activeHours, 1);
  const activeApps = (day ? day.apps : todayDay?.apps ?? review.topApps).slice(0, 3);
  const topAppMs = activeApps[0]?.[1] || 1;

  const weekday = (date: string) => new Date(`${date}T12:00:00`).toLocaleDateString([], { weekday: "narrow" });
  const dayLabel = (date: string) =>
    date === todayKey ? "Today" : new Date(`${date}T12:00:00`).toLocaleDateString([], { weekday: "short", month: "short", day: "numeric" });
  const fmtSec = (s: number) => `${String(Math.floor(s / 60)).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;

  const c = 2 * Math.PI * 19;
  const ringFrac = sprint ? Math.max(0, leftSec / sprint.totalSec) : goalPct / 100;

  const cycleGoal = () => {
    const steps = [2, 3, 4, 6];
    const next = steps[(steps.indexOf(goalHours) + 1) % steps.length];
    setGoalHours(next);
    try {
      localStorage.setItem("companion.goalHours", String(next));
    } catch {
      /* ignore */
    }
  };

  return (
    <div className="dw-focus">
      <div className="dw-focus-left">
        <div className="dw-focus-head">
          <div className="dw-score-ring" title={sprint ? `${sprint.kind === "focus" ? "Focus sprint" : "Break"} active` : `${goalPct}% of ${goalHours}h daily goal`}>
            <svg viewBox="0 0 46 46" width="46" height="46" aria-hidden="true">
              <circle cx="23" cy="23" r="19" className="dw-ring-track" />
              <circle
                cx="23"
                cy="23"
                r="19"
                className={`dw-ring-fill ${sprint?.kind === "break" ? "dw-ring-fill--amber" : "dw-ring-fill--cyan"}`}
                strokeDasharray={c}
                strokeDashoffset={c * (1 - ringFrac)}
              />
            </svg>
            <span className="dw-score-num">{sprint ? Math.ceil(leftSec / 60) : `${goalPct}%`}</span>
          </div>
          <div className="dw-focus-kpi">
            <span className="dw-label">
              {sprint ? (sprint.kind === "focus" ? "Focus Sprint" : "Break Time") : day ? dayLabel(day.date) : "Today's Goal"}
            </span>
            <span className="dw-focus-big">
              {sprint ? fmtSec(leftSec) : formatSpan(focusMs)}
              {!sprint && (
                <button className="dw-goal-chip" title="Click to change daily goal" onClick={cycleGoal}>
                  /{goalHours}h
                </button>
              )}
            </span>
          </div>
        </div>
        <div className="dw-focus-meta">
          {sprint
            ? `${sprint.kind === "focus" ? "Stay locked in" : "Rest your eyes"} · click to stop`
            : day
              ? `${day.firstActive !== null ? `${formatMinuteOfDay(day.firstActive)}–${formatMinuteOfDay(day.lastActive)}` : "No activity"} · ${day.agentTasks} AI`
              : remMs > 0
                ? `${formatSpan(remMs)} left · 🔥 ${review.currentStreak}d · Wk ${formatSpan(review.totalMs)}`
                : `Goal hit! ✓ · 🔥 ${review.currentStreak}d · Wk ${formatSpan(review.totalMs)}`}
        </div>
        <div className="dw-focus-actions">
          <button
            className={`dw-act ${sprint?.kind === "focus" ? "dw-act--on" : ""}`}
            onClick={() => toggleSprint("focus", 25)}
          >
            {sprint?.kind === "focus" ? "■ Stop" : "▶ 25m Focus"}
          </button>
          <button
            className={`dw-act ${sprint?.kind === "break" ? "dw-act--amber" : ""}`}
            onClick={() => toggleSprint("break", 5)}
          >
            {sprint?.kind === "break" ? "■ End" : "☕ 5m"}
          </button>
        </div>
      </div>

      <div className="dw-focus-right">
        <div className="dw-focus-toggle">
          <button className={mode === "week" ? "on" : ""} onClick={() => setMode("week")}>7d</button>
          <button className={mode === "apps" ? "on" : ""} onClick={() => setMode("apps")}>Apps</button>
          <button className={mode === "rhythm" ? "on" : ""} onClick={() => setMode("rhythm")}>24h</button>
        </div>
        {mode === "week" ? (
          <div className="dw-focus-bars">
            {review.days.map((d) => {
              const sel = selected === d.date;
              const best = review.best?.date === d.date;
              return (
                <button
                  key={d.date}
                  className={`dw-fbar ${sel ? "dw-fbar--sel" : ""}`}
                  title={`${dayLabel(d.date)} · ${formatSpan(d.focusMs)}`}
                  onClick={() => setSelected((cur) => (cur === d.date ? null : d.date))}
                >
                  <span className="dw-fbar-track">
                    <span className={`dw-fbar-fill ${best ? "dw-fbar-fill--best" : ""}`} style={{ height: `${Math.round((d.focusMs / maxMs) * 100)}%` }} />
                  </span>
                  <span className="dw-fbar-lbl">{weekday(d.date)}</span>
                </button>
              );
            })}
          </div>
        ) : mode === "apps" ? (
          <div className="dw-focus-applist">
            {activeApps.map(([app, ms]) => (
              <div key={app} className="dw-fapp">
                <div className="dw-fapp-top">
                  <b>{app}</b>
                  <span>{formatSpan(ms)}</span>
                </div>
                <div className="dw-fapp-track">
                  <i style={{ width: `${Math.max(6, Math.round((ms / topAppMs) * 100))}%` }} />
                </div>
              </div>
            ))}
          </div>
        ) : (
          <div className="dw-focus-rhythm">
            {activeHours.map((m, h) => (
              <span key={h} className="dw-fhr" title={`${String(h).padStart(2, "0")}:00 · ${m}m`}>
                <i style={{ height: `${Math.round((m / maxHr) * 100)}%` }} />
              </span>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}

const BODIES: Record<string, () => JSX.Element> = { clock: Clock, weather: WeatherCard, stats: Stats, calendar: Calendar, todos: Todos, media: Media, focus: FocusWeek };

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
