import { useEffect, useRef, useState } from "react";
import { agentKeyboard, type AgentUsage } from "../../ipc/agents";
import {
  addReminder,
  companionBreakDone,
  focusCompanion,
  getCompanionNote,
  getCompanionStatus,
  getHistory,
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
import { Orb, type OrbMood } from "./Orb";
import { setAwakeState, setCardPane, setCompanionStatus, setReminderList, useCompanionRuntime, type CardPane } from "./store";
import { weekReview } from "./week";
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
 * The companion, open. Left: the day (focus, the current stretch, breaks,
 * focus sessions), focus mode, a break, keep awake and reminders' rhythm.
 * Right: the quick note, the reminders, or the AIs' usage limits.
 */
export function CompanionCard({ mood, reduced, usage }: { mood: OrbMood; reduced: boolean; usage: readonly AgentUsage[] }) {
  const messages = useT();
  const t = messages.companion;
  const settings = useSettings().companion;
  const { awake, reminders, pane } = useCompanionRuntime();
  const status = useLiveStatus();
  const setPane = (p: CardPane) => setCardPane(p);
  const [awakeMenu, setAwakeMenu] = useState(false);
  const now = Date.now();

  const apply = (call: Promise<CompanionStatus>) => call.then(setCompanionStatus).catch(() => {});
  const snoozed = status && status.snoozedUntil > now ? status.snoozedUntil : 0;
  const focusLeft = status && status.focusUntil > now ? Math.ceil((status.focusUntil - now) / MIN) : 0;
  const setReminders = (change: Partial<typeof settings>) => updateSettings((s) => ({ ...s, companion: { ...s.companion, ...change } })).catch(() => {});
  const chooseAwake = (minutes: number | null) => {
    setAwake(minutes).then(setAwakeState).catch(() => {});
    setAwakeMenu(false);
  };

  return (
    <div className="companion-card">
      <div className="companion-side">
        <div className="companion-head">
          <Orb mood={mood} reduced={reduced} />
          <span className="companion-mood">{t.moods[mood]}</span>
        </div>
        <dl className="companion-stats">
          <Stat label={t.focusToday} value={status ? formatSpan(status.focusTodayMs) : "–"} />
          <Stat label={t.stretch} value={status ? formatSpan(status.streakMs) : "–"} />
          <Stat label={t.breaks} value={status ? String(status.breaksToday) : "–"} />
          <Stat label={t.sessions} value={status ? String(status.focusSessions) : "–"} />
        </dl>

        <div className="companion-actions">
          {focusLeft > 0 ? (
            <button className="nudge-button nudge-button--main" onClick={stop(() => apply(focusCompanion(0)))}>
              {t.focusLeft(focusLeft)} ✕
            </button>
          ) : (
            <>
              <button className="nudge-button nudge-button--main" onClick={stop(() => apply(focusCompanion(25)))}>
                {t.focus(25)}
              </button>
              <button className="nudge-button" onClick={stop(() => apply(focusCompanion(50)))}>
                {t.focus(50)}
              </button>
            </>
          )}
          <button className="nudge-button" onClick={stop(() => apply(companionBreakDone()))}>
            {t.tookBreak}
          </button>
        </div>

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
              ☕ {awake.on ? (awake.until ? t.awake.until(time(awake.until)) : t.awake.always) : t.awake.label}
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
                  {t.snooze60}
                </button>
              )}
            </>
          )}
        </div>
      </div>

      <div className="companion-pane">
        <div className="companion-panes" role="tablist">
          {(["note", "reminders", "usage", "week"] as const).map((p) => (
            <button key={p} role="tab" aria-selected={pane === p} className={`companion-pane-tab ${pane === p ? "companion-pane-tab--on" : ""}`} onClick={stop(() => setPane(p))}>
              {p === "note" ? t.note : p === "reminders" ? `${t.remindersTab}${reminders.length ? ` · ${reminders.length}` : ""}` : p === "usage" ? t.usage.tab : t.week.tab}
            </button>
          ))}
        </div>
        {pane === "note" && <NotePane />}
        {pane === "reminders" && <RemindersPane />}
        {pane === "usage" && <UsagePane usage={usage} name={messages.agents.name} />}
        {pane === "week" && <WeekPane />}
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

function UsagePane({ usage, name }: { usage: readonly AgentUsage[]; name(agent: string): string }) {
  const t = useT().companion.usage;
  return (
    <div className="companion-list">
      {usage.length === 0 && <p className="companion-empty">{t.none}</p>}
      {usage.map((u) => (
        <div key={u.agent} className="companion-usage">
          <span className="companion-usage-name">{name(u.agent)}</span>
          {u.windows.map((w) => {
            const used = Math.min(100, Math.max(0, w.used));
            const tone = used >= 95 ? "high" : used >= 80 ? "mid" : "low";
            return (
              <div key={w.minutes} className="companion-usage-row">
                <span className="companion-usage-label">{w.minutes === 300 ? t.fiveHours : t.week}</span>
                <span className="companion-bar">
                  <span className={`companion-bar-fill companion-bar-fill--${tone}`} style={{ transform: `scaleX(${used / 100})` }} />
                </span>
                <span className="companion-usage-pct">{Math.round(w.used)}%</span>
                {w.resetsAt && <span className="companion-usage-reset">{t.resets(time(w.resetsAt * 1000))}</span>}
              </div>
            );
          })}
        </div>
      ))}
      <p className="companion-empty companion-empty--small">{t.antigravity}</p>
    </div>
  );
}

/** The week in review: focus per day, how it compares, and one tip. */
function WeekPane() {
  const t = useT().companion.week;
  const [history, setHistory] = useState<CompanionDay[] | null>(null);
  useEffect(() => {
    let live = true;
    getHistory(14)
      .then((h) => live && setHistory(h))
      .catch(() => live && setHistory([]));
    return () => {
      live = false;
    };
  }, []);
  if (!history) return <div className="companion-list" />;
  const review = weekReview(history);
  const top = Math.max(...review.days.map((d) => d.focusMs), 1);
  const weekday = (date: string) => new Date(`${date}T12:00:00`).toLocaleDateString([], { weekday: "narrow" });
  return (
    <div className="companion-list companion-week">
      <div className="companion-chart" role="img" aria-label={t.chart(formatSpan(review.totalMs))}>
        {review.days.map((d) => (
          <div key={d.date} className="companion-chart-day" title={`${d.date} · ${formatSpan(d.focusMs)}`}>
            <span className="companion-chart-bar">
              <span className={`companion-chart-fill ${review.best?.date === d.date ? "companion-chart-fill--best" : ""}`} style={{ transform: `scaleY(${d.focusMs / top})` }} />
            </span>
            <span className="companion-chart-label">{weekday(d.date)}</span>
          </div>
        ))}
      </div>
      <p className="companion-week-line">
        <strong>{formatSpan(review.totalMs)}</strong> {t.focused}
        {review.changePct !== null && (
          <span className={review.changePct >= 0 ? "companion-up" : "companion-down"}>
            {" "}
            {review.changePct >= 0 ? "▲" : "▼"} {Math.abs(review.changePct)}%
          </span>
        )}
        {" · "}
        {t.perDay(formatSpan(review.avgMs))}
      </p>
      <p className="companion-week-line">
        {t.counts(review.sessions, review.breaks, review.agentTasks)}
        {review.lateNights > 0 && ` · ${t.lateNights(review.lateNights)}`}
        {review.distractingMs > 0 && ` · ${t.distracting(formatSpan(review.distractingMs))}`}
      </p>
      {review.topApps.length > 0 && <p className="companion-week-line companion-week-apps">{review.topApps.map(([app, ms]) => `${app} ${formatSpan(ms)}`).join(" · ")}</p>}
      <p className="companion-week-tip">{t.tips[review.tip]}</p>
    </div>
  );
}
