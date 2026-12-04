import { useEffect, useRef, useState } from "react";
import { agentKeyboard, type AgentUsage } from "../../ipc/agents";
import {
  addReminder,
  getCompanionNote,
  getCompanionStatus,
  getHistory,
  getUnsaved,
  openNightLight,
  type CompanionDay,
  removeReminder,
  setAwake,
  setCompanionNote,
  snoozeCompanion,
  unsnoozeCompanion,
  type CompanionStatus,
} from "../../ipc/companion";
import { useT } from "../../i18n";
import { updateSettings, useSettings } from "../../settings/store";
import { formatSpan } from "./format";
import { useLang } from "../../i18n";
import { calibrateClaude, getClaudeUsage, onClaudeUsage, type ClaudeUsage } from "../../ipc/claudeUsage";
import { AwakeGlyph } from "./useCompanion";
import { Pet, type PetMood, type Trick } from "./pet/Pet";
import type { Learned } from "./pet/learn";
import { line, type Persona, type Say } from "./pet/lines";
import { setAwakeState, setCardPane, setCompanionStatus, setReminderList, useCompanionRuntime, type CardPane } from "./store";
import { appName, dateKey, DEFAULT_GOAL_HOURS, formatMinuteOfDay, formatWeekMarkdown, heatmapDays, weekReview } from "./week";
import { clean, scanClean, type CleanItem } from "../../ipc/tools";
import { getPcLive, mbit, rate, runSpeedTest, size, type PcLive, type SpeedTest } from "../../ipc/pc";
import { hasTodos, parseNote, toggleTodo } from "./note";

/** The open card re-reads the backend's counts this often. */
const REFRESH_MS = 30_000;
/** Typing settles this long before the note is saved. */
const NOTE_SAVE_MS = 600;
const INTERVALS = [30, 45, 60, 90];
const AWAKE_CHOICES = [30, 60, 120, 240, 0];
const REMIND_IN = [10, 30, 60];
const MIN = 60_000;


const stop = (run: () => void) => (e: React.MouseEvent) => {
  e.stopPropagation();
  run();
};
const time = (ms: number) => new Date(ms).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });

/** Counts read while the card is open (and only then). */
function useLiveStatus(): CompanionStatus | null {
  const { status } = useCompanionRuntime();
  useEffect(() => {
    const read = () => getCompanionStatus().then(setCompanionStatus).catch(() => {});
    read();
    const timer = setInterval(read, REFRESH_MS);
    return () => clearInterval(timer);
  }, []);
  return status;
}

/** The island takes the keyboard while `typing`, and gives it back after. */
function useKeyboard(typing: boolean, field: React.RefObject<HTMLElement | null>) {
  useEffect(() => {
    if (!typing) return;
    agentKeyboard(true).catch(() => {});
    requestAnimationFrame(() => field.current?.focus());
    return () => {
      agentKeyboard(false).catch(() => {});
    };
  }, [typing, field]);
}

/** The quick note, loaded once, saved a moment after typing stops, and on the way out. */
function useNote(): [string | null, (text: string) => void] {
  const [text, setText] = useState<string | null>(null);
  const pending = useRef<string | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => {
    let live = true;
    getCompanionNote()
      .then((t) => live && setText(t))
      .catch(() => live && setText(""));
    return () => {
      live = false;
      clearTimeout(timer.current);
      if (pending.current !== null) setCompanionNote(pending.current).catch(() => {});
    };
  }, []);
  const change = (next: string) => {
    setText(next);
    pending.current = next;
    clearTimeout(timer.current);
    timer.current = setTimeout(() => {
      const value = pending.current;
      pending.current = null;
      if (value !== null) setCompanionNote(value).catch(() => {});
    }, NOTE_SAVE_MS);
  };
  return [text, change];
}

/**
 * The companion, open. Left: the pet. Middle: the day (focus, the current
 * stretch, breaks, sessions) and the apps that had your time. Right: the
 * note, reminders, AI limits, or the week. The tools have their own tab.
 */
export function CompanionCard({ mood, reduced, usage, learned, persona }: { mood: PetMood; reduced: boolean; usage: readonly AgentUsage[]; learned: Learned; persona: Persona }) {
  const messages = useT();
  const t = messages.companion;
  const settings = useSettings().companion;
  const { reminders, pane } = useCompanionRuntime();
  const status = useLiveStatus();
  const setPane = (p: CardPane) => setCardPane(p);
  const pet = settings.pet;
  const lang = useLang();

  // The pet's stage: what it says, and moments it is petted or fed.
  const [said, setSaid] = useState<string | null>(null);
  const [moment, setMoment] = useState<PetMood | null>(null);
  const [cue, setCue] = useState<{ trick: Trick; at: number } | null>(null);
  const timers = useRef<ReturnType<typeof setTimeout>[]>([]);
  useEffect(() => () => timers.current.forEach(clearTimeout), []);
  const later = (ms: number, run: () => void) => timers.current.push(setTimeout(run, ms));
  const speak = (what: Say, vars?: Record<string, string | number>) => {
    const text = line(what, persona, lang, vars);
    if (!text || !pet.speech) return;
    setSaid(text.replaceAll("{name}", pet.name));
    later(Math.min(6000, 2200 + text.length * 45), () => setSaid(null));
  };
  const petIt = () => {
    setMoment("pet");
    speak("pet");
    later(2400, () => setMoment(null));
  };
  const treat = () => {
    setCue({ trick: pet.kind === "pup" ? "bone" : "hop", at: Date.now() });
    speak("treat");
  };
  const play = () => {
    const show: Trick[] = ["dance", "chase", "trip", "peek"];
    show.forEach((trick, i) =>
      later(i * 2300, () => {
        setCue({ trick, at: Date.now() });
        speak(trick);
      }),
    );
  };


  return (
    <div className="companion-card">
      <div className="companion-stage">
        {said && <span className="companion-said">{said}</span>}
        <Pet
          kind={pet.kind}
          theme={pet.theme}
          mood={moment ?? mood}
          still={reduced}
          cue={cue}
          tempo={pet.tempo}
          className="companion-pet"
          label={t.petIt(pet.name)}
          onClick={stop(petIt)}
          onTrick={(trick) => {
            if (Math.random() < 0.6) speak(trick);
          }}
        />
        <span className="companion-name">{pet.name}</span>
        <span className="companion-mood">{t.petMoods[moment ?? mood]}</span>
        <div className="companion-play">
          <button className="companion-chip" onClick={stop(treat)}>
            {t.treat}
          </button>
          <button className="companion-chip" onClick={stop(play)}>
            {t.play}
          </button>
        </div>
      </div>
      <div className="companion-side">
        <dl className="companion-stats">
          <Stat label={t.focusToday} value={status ? formatSpan(status.focusTodayMs) : "–"} />
          <Stat label={t.stretch} value={status ? formatSpan(status.streakMs) : "–"} />
          <Stat label={t.breaks} value={status ? String(status.breaksToday) : "–"} />
          <Stat label={t.sessions} value={status ? String(status.focusSessions) : "–"} />
        </dl>

        <TodayApps />
      </div>

      <div className="companion-pane">
        <div className="companion-panes" role="tablist">
          {(["note", "reminders", "usage", "week"] as const).map((p) => (
            <button key={p} role="tab" aria-selected={pane === p} className={`companion-pane-tab ${pane === p ? "companion-pane-tab--on" : ""}`} onClick={stop(() => setPane(p))}>
              {p === "note" ? t.noteTab : p === "reminders" ? `${t.remindersTab}${reminders.length ? ` ${reminders.length}` : ""}` : p === "usage" ? t.usage.tab : t.week.tab}
            </button>
          ))}
        </div>
        {pane === "note" && <NotePane />}
        {pane === "reminders" && <RemindersPane />}
        {pane === "usage" && <UsagePane usage={usage} name={messages.agents.name} />}
        {pane === "week" && <WeekPane learned={learned} name={pet.name} />}
      </div>
    </div>
  );
}

function Stat({ label, value }: { label: string; value: string }) {
  return (
    <div>
      <dt>{label}</dt>
      <dd>{value}</dd>
    </div>
  );
}

function NotePane() {
  const t = useT().companion;
  const [note, setNote] = useNote();
  const [writing, setWriting] = useState(false);
  // A note with to-dos opens as a list to tick; a click on its text edits it.
  const [listing, setListing] = useState<boolean | null>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  useKeyboard(writing, field);
  // Never while writing: typing "[ ] " must not swap the editor away mid-word.
  const list = note !== null && !writing && (listing ?? hasTodos(note));
  if (list) {
    const edit = () => {
      setListing(false);
      setWriting(true);
    };
    return (
      <div className="companion-note companion-todos" onClick={stop(edit)}>
        {parseNote(note).map((line) =>
          line.kind === "todo" ? (
            <button key={line.index} className={`companion-todo ${line.done ? "companion-todo--done" : ""}`} role="checkbox" aria-checked={line.done} onClick={stop(() => setNote(toggleTodo(note, line.index)))}>
              <span className="companion-todo-box">{line.done ? "✓" : ""}</span>
              <span>{line.text}</span>
            </button>
          ) : (
            <p key={line.index} className="companion-todo-text">
              {line.text || " "}
            </p>
          ),
        )}
      </div>
    );
  }
  return (
    <textarea
      ref={field}
      className="companion-note"
      placeholder={t.notePlaceholder}
      aria-label={t.note}
      value={note ?? ""}
      disabled={note === null}
      spellCheck={false}
      onChange={(e) => setNote(e.target.value)}
      onClick={(e) => {
        e.stopPropagation();
        setWriting(true);
      }}
      onBlur={() => {
        setWriting(false);
        setListing(null);
      }}
      onKeyDown={(e) => {
        if (e.key === "Escape") field.current?.blur();
      }}
    />
  );
}

function RemindersPane() {
  const t = useT().companion;
  const { reminders } = useCompanionRuntime();
  const [text, setText] = useState("");
  const [typing, setTyping] = useState(false);
  const field = useRef<HTMLInputElement>(null);
  useKeyboard(typing, field);
  const add = (minutes: number) => {
    const what = text.trim();
    if (!what) {
      field.current?.focus();
      setTyping(true);
      return;
    }
    addReminder(what, Date.now() + minutes * MIN)
      .then((list) => {
        setReminderList(list);
        setText("");
      })
      .catch(() => {});
  };
  return (
    <div className="companion-list">
      <div className="companion-remind">
        <input
          ref={field}
          className="companion-input"
          placeholder={t.remindPlaceholder}
          value={text}
          maxLength={200}
          onChange={(e) => setText(e.target.value)}
          onClick={(e) => {
            e.stopPropagation();
            setTyping(true);
          }}
          onBlur={() => setTyping(false)}
          onKeyDown={(e) => {
            if (e.key === "Enter") add(30);
            if (e.key === "Escape") field.current?.blur();
          }}
        />
        {REMIND_IN.map((m) => (
          <button key={m} className="companion-chip" onClick={stop(() => add(m))}>
            {m < 60 ? `${m}′` : `${m / 60} h`}
          </button>
        ))}
      </div>
      {reminders.length === 0 ? (
        <p className="companion-empty">{t.noReminders}</p>
      ) : (
        <ul className="companion-rows">
          {reminders.map((r) => (
            <li key={r.id} className="companion-row">
              <span className="companion-row-time">{time(r.at)}</span>
              <span className="companion-row-text">{r.text}</span>
              <button
                className="companion-row-x"
                aria-label={t.reminder.remove}
                onClick={stop(() =>
                  removeReminder(r.id)
                    .then(setReminderList)
                    .catch(() => {}),
                )}
              >
                ✕
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

/** Claude's limits, read from its own files (exact when its status line reported, else learned). */
function useClaudeUsage(): ClaudeUsage | null {
  const [usage, setUsage] = useState<ClaudeUsage | null>(null);
  useEffect(() => {
    let live = true;
    let unlisten: (() => void) | undefined;
    getClaudeUsage().then((u) => live && setUsage(u)).catch(() => {});
    onClaudeUsage((u) => live && setUsage(u))
      .then((stop) => {
        if (live) unlisten = stop;
        else stop();
      })
      .catch(() => {});
    return () => {
      live = false;
      unlisten?.();
    };
  }, []);
  return usage;
}

function tokens(n: number): string {
  return n >= 1e6 ? `${(n / 1e6).toFixed(1)}M` : n >= 1e3 ? `${Math.round(n / 1e3)}k` : String(n);
}

function UsageRow({ label, pct, estimated, resetsAt, fallback }: { label: string; pct: number | null; estimated: boolean; resetsAt: number | null; fallback?: string }) {
  const t = useT().companion.usage;
  const used = pct === null ? 0 : Math.min(100, Math.max(0, pct));
  const tone = used >= 95 ? "high" : used >= 80 ? "mid" : "low";
  return (
    <div className="companion-usage-row">
      <span className="companion-usage-label">{label}</span>
      <span className="companion-bar">
        <span className={`companion-bar-fill companion-bar-fill--${tone}`} style={{ transform: `scaleX(${used / 100})` }} />
      </span>
      <span className="companion-usage-pct">{pct === null ? (fallback ?? "–") : `${estimated ? "≈" : ""}${Math.round(pct)}%`}</span>
      {resetsAt && <span className="companion-usage-reset">{t.resets(time(resetsAt * 1000))}</span>}
    </div>
  );
}

/** One-time calibration from the shares the Claude app shows. */
function MatchClaude() {
  const t = useT().companion.usage;
  const [five, setFive] = useState("");
  const [week, setWeek] = useState("");
  const [done, setDone] = useState(false);
  const num = (s: string) => {
    const n = Number(s);
    return s.trim() === "" || !Number.isFinite(n) ? null : Math.min(100, Math.max(0, n));
  };
  const save = () => {
    const f = num(five);
    const w = num(week);
    if (f === null && w === null) return;
    calibrateClaude(f, w)
      .then(() => {
        setDone(true);
        setFive("");
        setWeek("");
      })
      .catch(() => {});
  };
  return (
    <details className="companion-match" onClick={(e) => e.stopPropagation()}>
      <summary>{t.match}</summary>
      <p className="companion-empty companion-empty--small">{t.matchHint}</p>
      <div className="companion-match-row">
        <input type="number" min={0} max={100} placeholder={t.matchFive} aria-label={t.matchFive} value={five} onChange={(e) => setFive(e.target.value)} />
        <input type="number" min={0} max={100} placeholder={t.matchWeek} aria-label={t.matchWeek} value={week} onChange={(e) => setWeek(e.target.value)} onKeyDown={(e) => e.key === "Enter" && save()} />
        <button className="companion-chip" onClick={save}>
          {t.matchSave}
        </button>
      </div>
      {done && <p className="companion-empty companion-empty--small">{t.matched}</p>}
    </details>
  );
}

function UsagePane({ usage, name }: { usage: readonly AgentUsage[]; name(agent: string): string }) {
  const t = useT().companion.usage;
  const claude = useClaudeUsage();
  const others = usage.filter((u) => u.agent !== "claude");
  const learning = claude && claude.fiveHour.pct === null && claude.week.pct === null;
  return (
    <div className="companion-list">
      {claude && (
        <div className="companion-usage">
          <span className="companion-usage-name">{name("claude")}</span>
          <UsageRow label={t.fiveHours} pct={claude.fiveHour.pct} estimated={claude.fiveHour.estimated} resetsAt={claude.fiveHour.resetsAt} fallback={t.tokens(tokens(claude.fiveHour.tokens))} />
          <UsageRow label={t.week} pct={claude.week.pct} estimated={claude.week.estimated} resetsAt={claude.week.resetsAt} fallback={t.tokens(tokens(claude.week.tokens))} />
          {learning && <p className="companion-empty companion-empty--small">{t.calibrate}</p>}
          {!learning && !claude.exact && <p className="companion-empty companion-empty--small">{t.estimated}</p>}
          {!claude.exact && <MatchClaude />}
        </div>
      )}
      {others.map((u) => (
        <div key={u.agent} className="companion-usage">
          <span className="companion-usage-name">{name(u.agent)}</span>
          {u.windows.map((w) => (
            <UsageRow key={w.minutes} label={w.minutes === 300 ? t.fiveHours : t.week} pct={w.used} estimated={false} resetsAt={w.resetsAt} />
          ))}
        </div>
      ))}
      {!claude && others.length === 0 && <p className="companion-empty">{t.none}</p>}
      <p className="companion-empty companion-empty--small">{t.antigravity}</p>
    </div>
  );
}

const GOAL_STEPS = [2, 3, 4, 6];
const GOAL_KEY = "companion.goalHours";

function loadGoalHours(): number {
  try {
    const n = Number(localStorage.getItem(GOAL_KEY));
    return GOAL_STEPS.includes(n) ? n : DEFAULT_GOAL_HOURS;
  } catch {
    return DEFAULT_GOAL_HOURS;
  }
}

type WeekSub = "overview" | "rhythm" | "apps" | "trend";

/** Interactive 4-view Week Intelligence dashboard: Overview, 24h Rhythm, Apps & Categories, 8-Week Heatmap. */
function WeekPane({ learned, name }: { learned: Learned; name: string }) {
  const t = useT().companion.week;
  const [sub, setSub] = useState<WeekSub>("overview");
  const [weekOffset, setWeekOffset] = useState(0);
  const [selectedDate, setSelectedDate] = useState<string | null>(null);
  const [goalHours, setGoalHours] = useState<number>(loadGoalHours);
  const [copied, setCopied] = useState(false);
  const [history, setHistory] = useState<CompanionDay[] | null>(null);

  useEffect(() => {
    let live = true;
    getHistory(60)
      .then((h) => live && setHistory(h))
      .catch(() => live && setHistory([]));
    return () => {
      live = false;
    };
  }, []);

  if (!history) return <div className="companion-list" />;
  const goalMs = goalHours * 3_600_000;
  const review = weekReview(history, new Date(), weekOffset, goalMs);
  const selectedDay = selectedDate ? review.days.find((d) => d.date === selectedDate) ?? null : null;
  const chartMax = Math.max(goalMs, ...review.days.map((d) => d.focusMs + d.distractingMs), 3_600_000);
  const goalPct = Math.min(96, Math.round((goalMs / chartMax) * 100));
  const weekday = (date: string) => new Date(`${date}T12:00:00`).toLocaleDateString([], { weekday: "narrow" });
  const shortDate = (date: string) => new Date(`${date}T12:00:00`).toLocaleDateString([], { weekday: "short", month: "short", day: "numeric" });
  const rangeLabel = weekOffset === 0 ? "This week" : weekOffset === 1 ? "Last week" : `${weekOffset}w ago`;

  const cycleGoal = () => {
    const next = GOAL_STEPS[(GOAL_STEPS.indexOf(goalHours) + 1) % GOAL_STEPS.length];
    setGoalHours(next);
    try {
      localStorage.setItem(GOAL_KEY, String(next));
    } catch {
      /* ignore */
    }
  };

  const copyReport = () => {
    const md = formatWeekMarkdown(review, formatSpan);
    navigator.clipboard?.writeText(md).catch(() => {});
    setCopied(true);
    setTimeout(() => setCopied(false), 1400);
  };

  const activeHours = selectedDay ? selectedDay.hours : review.hours;
  const activeDistractHours = selectedDay ? selectedDay.distractHours : review.distractHours;
  const maxHourMin = Math.max(...activeHours.map((m, i) => m + (activeDistractHours[i] ?? 0)), 1);

  const heat = heatmapDays(history, new Date(), 56, goalMs);
  const total30dMs = heat.slice(-30).reduce((s, c) => s + c.focusMs, 0);

  const hourFmt = (h: number) => `${String(h).padStart(2, "0")}:00`;
  const peakRange =
    review.peakHour !== null
      ? `${hourFmt(review.peakHour)}–${hourFmt((review.peakHour + 2) % 24)}`
      : learned.peakStart !== null
        ? `${hourFmt(learned.peakStart)}–${hourFmt((learned.peakStart + 2) % 24)}`
        : "Learning…";

  const daysHitGoal = review.days.filter((d) => d.focusMs >= goalMs).length;
  const dayGoalPct = selectedDay ? Math.min(999, Math.round((selectedDay.focusMs / Math.max(1, goalMs)) * 100)) : Math.round((daysHitGoal / Math.max(1, review.activeDays)) * 100);

  return (
    <div className="companion-list companion-week">
      <div className="cw-bar">
        <div className="cw-subtabs" role="tablist">
          {(["overview", "rhythm", "apps", "trend"] as const).map((k) => (
            <button
              key={k}
              role="tab"
              aria-selected={sub === k}
              className={`cw-subtab ${sub === k ? "cw-subtab--on" : ""}`}
              onClick={stop(() => setSub(k))}
            >
              {k === "overview" ? "Week" : k === "rhythm" ? "24h" : k === "apps" ? "Apps" : "60d"}
            </button>
          ))}
        </div>
        <button className="cw-nav-btn" title="Copy Markdown report" onClick={stop(copyReport)}>
          {copied ? "✓" : "⎘"}
        </button>
      </div>
      <div className="cw-nav-row">
        <div className="cw-nav">
          <button className="cw-nav-btn" title="Previous week" disabled={weekOffset >= 7} onClick={stop(() => { setWeekOffset((w) => Math.min(7, w + 1)); setSelectedDate(null); })}>
            ‹
          </button>
          <span className="cw-range">{rangeLabel}</span>
          <button className="cw-nav-btn" title="Next week" disabled={weekOffset === 0} onClick={stop(() => { setWeekOffset((w) => Math.max(0, w - 1)); setSelectedDate(null); })}>
            ›
          </button>
        </div>
        <div className="cw-nav-meta">
          {review.currentStreak > 0 && <span className="cw-streak">🔥 {review.currentStreak}d</span>}
          <button className="cw-goal-btn" title="Click to change daily focus goal" onClick={stop(cycleGoal)}>
            Goal {goalHours}h
          </button>
        </div>
      </div>

      {sub === "overview" && (
        <>
          <div className="cw-hero">
            <span className="cw-score" title={selectedDay ? `${dayGoalPct}% of ${goalHours}h daily goal` : `Weekly Focus Score (${review.focusScore}/100)`}>
              <b>{selectedDay ? `${Math.min(100, dayGoalPct)}%` : review.focusScore}</b>
              {!selectedDay && <small>/100</small>}
            </span>
            <div className="cw-hero-main">
              <div className="cw-hero-top">
                <strong>{selectedDay ? formatSpan(selectedDay.focusMs) : formatSpan(review.totalMs)}</strong>
                {!selectedDay && review.changePct !== null && (
                  <span className={review.changePct >= 0 ? "companion-up" : "companion-down"}>
                    {review.changePct >= 0 ? "▲" : "▼"} {Math.abs(review.changePct)}%
                  </span>
                )}
                {selectedDay && (
                  <button className="cw-pill-btn" onClick={stop(() => setSelectedDate(null))}>
                    {shortDate(selectedDay.date)} ×
                  </button>
                )}
              </div>
              <div className="cw-hero-sub">
                <span>
                  {selectedDay
                    ? `${formatMinuteOfDay(selectedDay.firstActive)}–${formatMinuteOfDay(selectedDay.lastActive)}`
                    : `${t.perDay(formatSpan(review.avgMs))} · ${daysHitGoal}/${review.activeDays}d hit goal`}
                </span>
              </div>
            </div>
          </div>

          <div className="companion-chart cw-chart" role="img" aria-label={t.chart(formatSpan(review.totalMs))}>
            <span className="cw-goal-line" style={{ bottom: `calc(${goalPct}% + 13px)` }} aria-hidden="true" />
            {review.days.map((d) => {
              const sel = selectedDate === d.date;
              const best = review.best?.date === d.date;
              const focusFrac = Math.min(1, d.focusMs / chartMax);
              const distFrac = Math.min(1 - focusFrac, d.distractingMs / chartMax);
              return (
                <button
                  key={d.date}
                  className={`companion-chart-day cw-day-btn ${sel ? "cw-day-btn--sel" : ""}`}
                  title={`${shortDate(d.date)} · ${formatSpan(d.focusMs)} focus${d.distractingMs ? ` · ${formatSpan(d.distractingMs)} drift` : ""}`}
                  onClick={stop(() => setSelectedDate((cur) => (cur === d.date ? null : d.date)))}
                >
                  <span className="companion-chart-bar">
                    {distFrac > 0 && (
                      <span
                        className="cw-chart-drift"
                        style={{ height: `${distFrac * 100}%`, bottom: `${focusFrac * 100}%` }}
                      />
                    )}
                    <span
                      className={`companion-chart-fill ${best ? "companion-chart-fill--best" : ""}`}
                      style={{ transform: `scaleY(${focusFrac})` }}
                    />
                  </span>
                  <span className="companion-chart-label">{weekday(d.date)}</span>
                </button>
              );
            })}
          </div>

          <div className="cw-grid">
            <div className="cw-stat">
              <span>{selectedDay ? "Top app" : "Peak window"}</span>
              <b>{selectedDay ? (selectedDay.apps[0] ? `${selectedDay.apps[0][0]} · ${formatSpan(selectedDay.apps[0][1])}` : "–") : peakRange}</b>
            </div>
            <div className="cw-stat">
              <span>AI tasks</span>
              <b>{selectedDay ? `${selectedDay.agentTasks} tasks` : `${review.agentTasks} tasks`}</b>
            </div>
            <div className="cw-stat">
              <span>Sessions · Breaks</span>
              <b>{selectedDay ? `${selectedDay.sessions} · ${selectedDay.breaks}` : `${review.sessions} · ${review.breaks}`}</b>
            </div>
            <div className="cw-stat">
              <span>{selectedDay ? "Goal progress" : "Late nights"}</span>
              <b>{selectedDay ? `${dayGoalPct}% of ${goalHours}h` : `${review.lateNights}d${review.lateMs > 0 ? ` (${formatSpan(review.lateMs)})` : ""}`}</b>
            </div>
          </div>
        </>
      )}

      {sub === "rhythm" && (
        <>
          <div className="cw-rhythm" aria-label="24-hour focus and distraction rhythm">
            {activeHours.map((m, h) => {
              const dm = activeDistractHours[h] ?? 0;
              const fPct = (m / maxHourMin) * 100;
              const dPct = (dm / maxHourMin) * 100;
              const isPeak = review.peakHour !== null && (h === review.peakHour || h === review.peakHour + 1);
              return (
                <div key={h} className="cw-hr" title={`${hourFmt(h)} · ${m}m focus${dm ? ` · ${dm}m drift` : ""}`}>
                  <span className="cw-hr-track">
                    {dPct > 0 && <span className="cw-hr-drift" style={{ height: `${dPct}%`, bottom: `${fPct}%` }} />}
                    <span className={`cw-hr-fill ${isPeak ? "cw-hr-fill--peak" : ""}`} style={{ height: `${fPct}%` }} />
                  </span>
                </div>
              );
            })}
          </div>
          <div className="cw-hr-axis">
            <span>12a</span>
            <span>6a</span>
            <span>12p</span>
            <span>6p</span>
            <span>11p</span>
          </div>
          <div className="cw-grid">
            <div className="cw-stat">
              <span>Peak 2h window</span>
              <b>{peakRange}</b>
            </div>
            <div className="cw-stat">
              <span>Drift hour</span>
              <b>{review.driftHour !== null ? hourFmt(review.driftHour) : "None"}</b>
            </div>
            <div className="cw-stat">
              <span>Typical day</span>
              <b>{review.avgStartMin !== null ? `${formatMinuteOfDay(review.avgStartMin)}–${formatMinuteOfDay(review.avgEndMin)}` : "–"}</b>
            </div>
            <div className="cw-stat">
              <span>After midnight</span>
              <b>{review.lateMs > 0 ? formatSpan(review.lateMs) : "0 min"}</b>
            </div>
          </div>
        </>
      )}

      {sub === "apps" && (
        <>
          {review.categories.length > 0 && (
            <div className="cw-cats">
              <div className="cw-cat-bar">
                {review.categories.map((c) => (
                  <span key={c.id} className={`cw-cat-seg cw-cat--${c.id}`} style={{ width: `${Math.max(4, c.pct)}%` }} title={`${c.label} · ${c.pct}%`} />
                ))}
              </div>
              <div className="cw-cat-legend">
                {review.categories.slice(0, 4).map((c) => (
                  <span key={c.id} className="cw-cat-chip">
                    <i className={`cw-cat--${c.id}`} />
                    {c.label} {c.pct}%
                  </span>
                ))}
              </div>
            </div>
          )}
          <div className="cw-apps">
            {(selectedDay ? selectedDay.apps.map(([app, ms]) => ({ name: app, ms, pct: selectedDay.focusMs > 0 ? Math.round((ms / selectedDay.focusMs) * 100) : 0, changePct: null as number | null })) : review.appTrends).map((a, _, arr) => {
              const topMs = arr[0]?.ms || 1;
              return (
                <div key={a.name} className="cw-app-row">
                  <span className="cw-app-name">{a.name}</span>
                  <span className="cw-app-track">
                    <span className="cw-app-fill" style={{ width: `${Math.max(4, (a.ms / topMs) * 100)}%` }} />
                  </span>
                  <span className="cw-app-time">{formatSpan(a.ms)}</span>
                  {a.changePct !== null && (
                    <span className={`cw-app-delta ${a.changePct >= 0 ? "companion-up" : "companion-down"}`}>
                      {a.changePct >= 0 ? "+" : ""}{a.changePct}%
                    </span>
                  )}
                </div>
              );
            })}
            {review.appTrends.length === 0 && <p className="companion-empty">No app activity yet</p>}
          </div>
        </>
      )}

      {sub === "trend" && (
        <>
          <div className="cw-heat" role="img" aria-label="8-week focus heatmap">
            {heat.map((c, idx) => (
              <button
                key={c.date}
                className={`cw-cell cw-cell--${c.level}`}
                title={`${shortDate(c.date)} · ${formatSpan(c.focusMs)}`}
                onClick={stop(() => {
                  const daysAgo = heat.length - 1 - idx;
                  setWeekOffset(Math.min(7, Math.floor(daysAgo / 7)));
                  setSelectedDate(c.date);
                  setSub("overview");
                })}
              />
            ))}
          </div>
          <div className="cw-grid">
            <div className="cw-stat">
              <span>Current streak</span>
              <b>🔥 {review.currentStreak}d</b>
            </div>
            <div className="cw-stat">
              <span>Best streak</span>
              <b>{review.bestStreak}d</b>
            </div>
            <div className="cw-stat">
              <span>30-day focus</span>
              <b>{formatSpan(total30dMs)}</b>
            </div>
            <div className="cw-stat">
              <span>Best day</span>
              <b>{review.best ? `${shortDate(review.best.date).split(",")[0]} · ${formatSpan(review.best.focusMs)}` : "–"}</b>
            </div>
          </div>
          <p className="companion-week-tip">
            <strong>{name}:</strong> {t.tips[review.tip]}
          </p>
        </>
      )}
    </div>
  );
}

/** Today's apps: what is in front now, and the ones that had your time. */
function TodayApps() {
  const t = useT().companion;
  const { activity } = useCompanionRuntime();
  const [apps, setApps] = useState<[string, number][]>([]);
  useEffect(() => {
    let live = true;
    const read = () =>
      getHistory(1)
        .then(([day]) => {
          if (!live || !day || day.date !== dateKey(new Date())) return;
          const merged = new Map<string, number>();
          for (const [exe, ms] of Object.entries(day.apps)) if (exe !== "other") merged.set(appName(exe), (merged.get(appName(exe)) ?? 0) + ms);
          setApps([...merged].sort((a, b) => b[1] - a[1]).slice(0, 4));
        })
        .catch(() => {});
    read();
    const timer = setInterval(read, REFRESH_MS);
    return () => {
      live = false;
      clearInterval(timer);
    };
  }, []);
  const top = apps[0]?.[1] ?? 1;
  return (
    <div className="companion-apps">
      <span className="companion-apps-now">{activity ? t.now(activity.app) : t.appsToday}</span>
      {apps.length === 0 && <span className="companion-empty">{t.noApps}</span>}
      {apps.map(([app, ms]) => (
        <div key={app} className="companion-app">
          <span className="companion-app-name">{app}</span>
          <span className="companion-bar">
            <span className="companion-bar-fill companion-bar-fill--low" style={{ transform: `scaleX(${ms / top})` }} />
          </span>
          <span className="companion-app-time">{formatSpan(ms)}</span>
        </div>
      ))}
    </div>
  );
}

/** Every tool in one place: focus, breaks, keep awake, clean up, night light, unsaved work. */
export function ToolsPanel() {
  const t = useT().companion;
  const settings = useSettings().companion;
  const { awake } = useCompanionRuntime();
  const status = useLiveStatus();
  const [awakeMenu, setAwakeMenu] = useState(false);
  const now = Date.now();
  const apply = (call: Promise<CompanionStatus>) => call.then(setCompanionStatus).catch(() => {});
  const snoozed = status && status.snoozedUntil > now ? status.snoozedUntil : 0;
  const setReminders = (change: Partial<typeof settings>) => updateSettings((s) => ({ ...s, companion: { ...s.companion, ...change } })).catch(() => {});
  const chooseAwake = (minutes: number | null) => {
    setAwake(minutes).then(setAwakeState).catch(() => {});
    setAwakeMenu(false);
  };

  const [unsaved, setUnsaved] = useState<string[] | null>(null);
  return (
    <div className="companion-tools">
      <section className="companion-tool">
        <h4>{t.tools.focus}</h4>
        <p className="companion-empty companion-empty--small">{t.tools.auto}</p>
        <div className="companion-reminders">
          {awakeMenu ? (
            <>
              {AWAKE_CHOICES.map((m) => (
                <button key={m} className="companion-chip" onClick={stop(() => chooseAwake(m))}>
                  {m === 0 ? t.awake.forever : m < 60 ? `${m}′` : `${m / 60} h`}
                </button>
              ))}
              {awake.on && (
                <button className="companion-chip" onClick={stop(() => chooseAwake(null))}>
                  {t.awake.off}
                </button>
              )}
            </>
          ) : (
            <button className={`companion-chip ${awake.on ? "companion-chip--on" : ""}`} aria-pressed={awake.on} onClick={stop(() => setAwakeMenu(true))}>
              <AwakeGlyph /> {awake.on ? (awake.until ? t.awake.until(time(awake.until)) : t.awake.always) : t.awake.label}
            </button>
          )}
        </div>

        <div className="companion-reminders">
          {snoozed ? (
            <button className="companion-chip companion-chip--on" title={t.unsnooze} onClick={stop(() => apply(unsnoozeCompanion()))}>
              {t.snoozedUntil(time(snoozed))} ✕
            </button>
          ) : (
            <>
              <button className={`companion-chip ${settings.nudges ? "companion-chip--on" : ""}`} aria-pressed={settings.nudges} onClick={stop(() => setReminders({ nudges: !settings.nudges }))}>
                {t.reminders}
              </button>
              {settings.nudges &&
                INTERVALS.map((m) => (
                  <button key={m} className={`companion-chip ${settings.nudgeMinutes === m ? "companion-chip--on" : ""}`} aria-pressed={settings.nudgeMinutes === m} onClick={stop(() => setReminders({ nudgeMinutes: m }))}>
                    {m}′
                  </button>
                ))}
              {settings.nudges && (
                <button className="companion-chip" onClick={stop(() => apply(snoozeCompanion(60)))}>
                  {t.snoozeFor(t.snooze60)}
                </button>
              )}
            </>
          )}
        </div>

      </section>
      <section className="companion-tool">
        <InternetTool />
      </section>
      <section className="companion-tool">
        <CleanTool />
        <div className="companion-reminders companion-tool-foot">
          <button className="companion-chip" onClick={stop(() => openNightLight().catch(() => {}))}>
            {t.tools.nightLight}
          </button>
          <button className="companion-chip" onClick={stop(() => getUnsaved().then(setUnsaved).catch(() => setUnsaved([])))}>
            {t.tools.unsaved}
          </button>
        </div>
        {unsaved && <p className="companion-empty companion-empty--small">{unsaved.length ? t.unsaved.text(unsaved.join(", ")) : t.tools.allSaved}</p>}
      </section>
    </div>
  );
}

const gb = (bytes: number) => (bytes >= 1e9 ? `${(bytes / 1e9).toFixed(1)} GB` : `${Math.max(1, Math.round(bytes / 1e6))} MB`);

/** Live internet speed, a speed test, downloads and exports in progress, and the graphics load. */
function InternetTool() {
  const t = useT().companion.tools;
  const [live, setLive] = useState<PcLive | null>(null);
  const [test, setTest] = useState<SpeedTest | "running" | "failed" | null>(null);
  useEffect(() => {
    let on = true;
    const look = () => getPcLive(true).then((l) => on && setLive(l)).catch(() => {});
    look();
    const id = setInterval(look, 1000);
    return () => {
      on = false;
      clearInterval(id);
    };
  }, []);
  const startTest = () => {
    setTest("running");
    runSpeedTest().then(setTest).catch(() => setTest("failed"));
  };
  const busy = (live?.downloads.length ?? 0) + (live?.exports.length ?? 0) > 0;
  return (
    <>
      <h4>{t.internet}</h4>
      <div className="companion-speed" title={t.pingHint}>
        <span><small>↓</small> {live ? mbit(live.downBps) : "–"}</span>
        <span><small>↑</small> {live ? mbit(live.upBps) : "–"}</span>
      </div>
      <p className="companion-speed-sub">
        {live?.pingMs != null ? `${live.pingMs} ms` : "–"} · {t.gpu} {live?.gpu != null ? `${live.gpu}%` : t.gpuNone}
      </p>
      {busy && (
        <ul className="companion-live-list">
          {live!.exports.map((e) => (
            <li key={e.app}>
              <span className="companion-live-name">{t.exportFor(e.app, e.minutes)}</span>
            </li>
          ))}
          {live!.downloads.map((d) => (
            <li key={d.name}>
              <span className="companion-live-name" title={d.name}>{d.name}</span>
              <span>{size(d.bytes)}{d.bps ? ` · ${rate(d.bps)}` : ""}</span>
            </li>
          ))}
        </ul>
      )}
      <div className="companion-reminders companion-tool-foot">
        <button className="companion-chip" disabled={test === "running"} title={t.testHint} onClick={stop(startTest)}>
          {test === "running" ? t.testing : test && typeof test === "object" ? t.tested(String(test.downMbps), String(test.upMbps), test.pingMs) : test === "failed" ? t.testFailed : t.speedTest}
        </button>
      </div>
    </>
  );
}

/** Clean up: scans first, shows sizes, cleans only what is ticked. */
function CleanTool() {
  const t = useT().companion.tools;
  const [items, setItems] = useState<CleanItem[] | null>(null);
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [busy, setBusy] = useState<"scan" | "clean" | null>(null);
  const [freed, setFreed] = useState<number | null>(null);
  const scan = () => {
    setBusy("scan");
    setFreed(null);
    scanClean()
      .then((found) => {
        setItems(found);
        setPicked(new Set(found.filter((i) => i.safe && i.bytes > 0).map((i) => i.id)));
      })
      .catch(() => setItems([]))
      .finally(() => setBusy(null));
  };
  const run = () => {
    setBusy("clean");
    clean([...picked])
      .then((r) => {
        setFreed(r.freed);
        setItems(null);
      })
      .catch(() => {})
      .finally(() => setBusy(null));
  };
  const total = (items ?? []).filter((i) => picked.has(i.id)).reduce((n, i) => n + i.bytes, 0);
  return (
    <>
      <h4>{t.clean}</h4>
      {!items && (
        <div className="companion-reminders">
          <button className="companion-chip companion-chip--on" disabled={busy !== null} onClick={stop(scan)}>
            {busy === "scan" ? t.scanning : t.scan}
          </button>
          {freed !== null && <span className="companion-empty">{t.freed(gb(freed))}</span>}
        </div>
      )}
      {items && (
        <div className="companion-clean">
          {items.map((i) => (
            <label key={i.id} className="companion-clean-row" onClick={(e) => e.stopPropagation()}>
              <input
                type="checkbox"
                checked={picked.has(i.id)}
                disabled={i.bytes === 0}
                onChange={(e) => {
                  const next = new Set(picked);
                  if (e.target.checked) next.add(i.id);
                  else next.delete(i.id);
                  setPicked(next);
                }}
              />
              <span>
                {t.kinds[i.id as keyof typeof t.kinds] ?? i.id}
                {i.needsClosed ? ` · ${t.closeFirst(i.needsClosed)}` : ""}
              </span>
              <span>{gb(i.bytes)}</span>
            </label>
          ))}
          <div className="companion-reminders">
            <button className="companion-chip companion-chip--on" disabled={busy !== null || total === 0} onClick={stop(run)}>
              {busy === "clean" ? t.cleaning : t.cleanNow(gb(total))}
            </button>
            <button className="companion-chip" onClick={stop(() => setItems(null))}>
              {t.cancel}
            </button>
          </div>
          <span className="companion-empty companion-empty--small">{t.never}</span>
        </div>
      )}
    </>
  );
}
