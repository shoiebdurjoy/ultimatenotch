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
import { appName, dateKey, weekReview } from "./week";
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

/** The week in review: focus per day, how it compares, and one tip. */
function WeekPane({ learned, name }: { learned: Learned; name: string }) {
  const t = useT().companion.week;
  const hour = (h: number) => `${String(h).padStart(2, "0")}:00`;
  const insights = [
    learned.peakStart !== null ? t.learnedPeak(hour(learned.peakStart), hour(learned.peakStart + 2)) : null,
    learned.distractHour !== null ? t.learnedDrift(hour(learned.distractHour)) : null,
    learned.acceptRate !== null ? t.learnedNudges(Math.round(learned.acceptRate * 100)) : null,
  ].filter(Boolean);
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
      <p className="companion-week-line companion-learned">
        {insights.length ? `${t.learned(name)} ${insights.join(" · ")}` : t.learning(name, learned.days)}
      </p>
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
