/**
 * The Widgets tab: world clocks, the weather, a to-do list and the PC's
 * load. Everything here updates only while the tab shows: clocks on the
 * minute, the load every two seconds, the weather every half hour.
 */
import { useEffect, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { useSettings } from "../../settings/store";
import { localeOf, useLang, useT } from "../../i18n";
import { getWidgetStats, weatherAt, weatherGlyph, type Weather } from "../../ipc/widgets";
import type { GameStats } from "../../ipc/game";
import { loadTodos, saveTodos, type Todo } from "./todos";
import "./widgets.css";

const spring = { type: "spring", stiffness: 520, damping: 38 } as const;
const STATS_MS = 2000;
const WEATHER_MS = 30 * 60_000;

/** The time in a zone, "14:05", and its city ("Dhaka" from "Asia/Dhaka"). */
export function zoneTime(zone: string, now: Date, locale?: string): { city: string; time: string } | null {
  try {
    const time = new Intl.DateTimeFormat(locale, { timeZone: zone, hour: "2-digit", minute: "2-digit" }).format(now);
    const city = zone.split("/").pop()!.replace(/_/g, " ");
    return { city, time };
  } catch {
    return null;
  }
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

function Clocks({ zones }: { zones: string[] }) {
  const now = useMinute();
  const locale = localeOf(useLang());
  const t = useT().widgets;
  const shown = zones.map((z) => zoneTime(z, now, locale)).filter((z): z is NonNullable<typeof z> => z !== null);
  return (
    <div className="wg-card wg-clocks">
      {shown.length === 0 ? (
        <span className="wg-hint">{t.noClocks}</span>
      ) : (
        shown.slice(0, 3).map((z) => (
          <div key={z.city} className="wg-clock">
            <span className="wg-big">{z.time}</span>
            <span className="wg-small">{z.city}</span>
          </div>
        ))
      )}
    </div>
  );
}

function WeatherCard() {
  const city = useSettings().widgets.city;
  const t = useT().widgets;
  const [weather, setWeather] = useState<Weather | null>(null);
  useEffect(() => {
    if (!city) return;
    let live = true;
    const load = () => weatherAt(city.lat, city.lon).then((w) => live && setWeather(w)).catch(() => {});
    load();
    const timer = setInterval(load, WEATHER_MS);
    return () => {
      live = false;
      clearInterval(timer);
    };
  }, [city?.lat, city?.lon]);
  if (!city)
    return (
      <div className="wg-card wg-weather">
        <span className="wg-hint">{t.noCity}</span>
      </div>
    );
  return (
    <div className="wg-card wg-weather">
      <span className="wg-glyph" aria-hidden="true">
        {weather ? weatherGlyph(weather.code, weather.day) : "·"}
      </span>
      <div className="wg-col">
        <span className="wg-big">{weather ? `${Math.round(weather.temp)}°` : "–"}</span>
        <span className="wg-small">
          {city.name}
          {weather ? ` · ${Math.round(weather.low)}° / ${Math.round(weather.high)}°` : ""}
        </span>
      </div>
    </div>
  );
}

function Bar({ label, value }: { label: string; value: number | null }) {
  return (
    <div className="wg-bar">
      <span className="wg-small">{label}</span>
      <span className="wg-track">
        <motion.span className="wg-fill" animate={{ scaleX: (value ?? 0) / 100 }} transition={spring} />
      </span>
      <span className="wg-num">{value ?? "–"}</span>
    </div>
  );
}

function Stats() {
  const [stats, setStats] = useState<GameStats | null>(null);
  useEffect(() => {
    let live = true;
    const load = () => getWidgetStats().then((s) => live && setStats(s)).catch(() => {});
    load();
    const timer = setInterval(load, STATS_MS);
    return () => {
      live = false;
      clearInterval(timer);
    };
  }, []);
  return (
    <div className="wg-card wg-stats">
      <Bar label="CPU" value={stats?.cpu ?? null} />
      <Bar label="GPU" value={stats?.gpu ?? null} />
      <Bar label="RAM" value={stats?.ram ?? null} />
    </div>
  );
}

function Todos() {
  const t = useT().widgets;
  const [todos, setTodos] = useState<Todo[]>(loadTodos);
  const [text, setText] = useState("");
  const update = (next: Todo[]) => {
    setTodos(next);
    saveTodos(next);
  };
  return (
    <div className="wg-card wg-todos">
      <input
        className="wg-input"
        value={text}
        placeholder={t.todoPlaceholder}
        onClick={(e) => e.stopPropagation()}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && text.trim()) {
            update([{ id: Date.now(), text: text.trim().slice(0, 120), done: false }, ...todos].slice(0, 30));
            setText("");
          }
        }}
      />
      <div className="wg-todo-list">
        <AnimatePresence initial={false}>
          {todos.map((todo) => (
            <motion.button
              key={todo.id}
              layout
              className={`wg-todo ${todo.done ? "wg-todo--done" : ""}`}
              initial={{ opacity: 0, y: -4 }}
              animate={{ opacity: 1, y: 0 }}
              exit={{ opacity: 0, x: 16 }}
              transition={spring}
              title={todo.done ? t.todoRemove : t.todoDone}
              onClick={(e) => {
                e.stopPropagation();
                // First click ticks it; a second click on a done one removes it.
                update(todo.done ? todos.filter((x) => x.id !== todo.id) : todos.map((x) => (x.id === todo.id ? { ...x, done: true } : x)));
              }}
            >
              <span className="wg-check" aria-hidden="true" />
              <span className="wg-todo-text">{todo.text}</span>
            </motion.button>
          ))}
        </AnimatePresence>
      </div>
    </div>
  );
}

/** The Widgets tab. */
export function WidgetsView() {
  const zones = useSettings().widgets.clocks;
  return (
    <div className="wg">
      <div className="wg-col wg-left">
        <Clocks zones={zones} />
        <WeatherCard />
        <Stats />
      </div>
      <Todos />
    </div>
  );
}

export const WIDGETS_SIZE: [number, number, number] = [520, 236, 28];
