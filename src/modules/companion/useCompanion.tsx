/**
 * Everything the companion does on the island, in one hook: the orb in the
 * resting pill (with focus time left and keep awake), what it says (break
 * nudges, reminders, a focus session ending, the internet, AI limits), its
 * open card, and focus mode quieting the island.
 *
 * Off, it listens to nothing, schedules nothing, and leaves the island as it was.
 */
import { useCallback, useEffect, useRef, useState, type Dispatch, type ReactNode } from "react";
import type { Size } from "../../island/geometry";
import type { IslandController } from "../../machine/controller";
import type { IslandEvent } from "../../machine/island-machine";
import { agentSound, type AgentSession, type AgentUsage } from "../../ipc/agents";
import {
  addReminder,
  companionAgentDone,
  companionBreakDone,
  focusCompanion,
  getHistory,
  getUnsaved,
  openNightLight,
  onCompanionNudge,
  onDistraction,
  onFocusDone,
  getFeeling,
  onDrift,
  onFeeling,
  type Feeling,
  onHealth,
  onMoment,
  onNetwork,
  onReminder,
  snoozeCompanion,
  type CompanionMoment,
  type CompanionStatus,
} from "../../ipc/companion";
import type { CalendarEvent } from "../../ipc/calendar";
import { onClaudeStep } from "../../ipc/claudeUsage";
import { getPcLive, onDownloadDone, onExportDone, onSlowConnection, rate, size, type PcLive } from "../../ipc/pc";
import { countdown, liveActivities, type LiveActivity } from "./activities";
import { openLink } from "../../ipc/notifications";
import { useLang, useT } from "../../i18n";
import { useSettings } from "../../settings/store";
import { IdleClock } from "../clock/Clock";
import { SYSTEM_PEEK_PREFIX } from "../system/store";
import { CompanionCard, ToolsPanel } from "./CompanionCard";
import { CompanionNotice, noticeSize, type Notice } from "./CompanionNotice";
import { formatSpan } from "./format";
import { useMood } from "./Orb";
import type { Mood } from "./mood";
import { Pet, type PetMood } from "./pet/Pet";
import { autoPersona, learn, type Learned } from "./pet/learn";
import { line, type Persona, type Say } from "./pet/lines";
import { refreshCompanion, setCardPane, setCompanionStatus, setReminderList, startCompanionRuntime, useCompanionRuntime, type CardPane } from "./store";
import { appName, dateKey } from "./week";
import { usageAlerts, type UsageAlert } from "./usage";

export const COMPANION_PEEK = "companion:notice";

const NUDGE_MS = 20_000;
const REMINDER_MS = 30_000;
const INFO_MS = 7_000;
/** An agent left waiting rings again after these many minutes. */
const AGENT_RINGS_MIN = [3, 8, 15];
/** A meeting is announced this long before it starts. */
const MEETING_PREP_MS = 2 * 60_000;
const PILL: Size = [150, 34, 17];
/** What it learned is refreshed this often (it changes by the day). */
const LEARN_EVERY_MS = 6 * 3_600_000;

/** The pet's mood for the companion's. */
export const PET_MOOD: Record<Mood, PetMood> = { chill: "idle", focus: "focus", music: "music", working: "working", attention: "attention", done: "done", sleepy: "sleep" };
const PILL_FOCUS_EXTRA = 34;
const PILL_AWAKE_EXTRA = 20;
/** A live activity on the right of the pill, and the camera/mic dots. */
const PILL_ACTIVITY_EXTRA = 92;
const PILL_DOT_EXTRA = 14;
/** The pill looks at the PC this often for its live activities. */
const LIVE_EVERY_MS = 3000;

const MIN = 60_000;
const time = (ms: number) => new Date(ms).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });

/** Subscribes to a Tauri event while `on`, without leaking a late subscription. */
function useListen<T>(on: boolean, subscribe: (cb: (value: T) => void) => Promise<() => void>, handle: (value: T) => void) {
  const latest = useRef(handle);
  latest.current = handle;
  useEffect(() => {
    if (!on) return;
    let live = true;
    let unlisten: (() => void) | undefined;
    subscribe((v) => latest.current(v))
      .then((stop) => {
        if (live) unlisten = stop;
        else stop();
      })
      .catch(() => {});
    return () => {
      live = false;
      unlisten?.();
    };
  }, [on, subscribe]);
}

/** Re-renders as each minute of a running focus session passes, and when it ends. */
function useFocusClock(focusUntil: number): number {
  const [now, setNow] = useState(() => Date.now());
  // A new session starts from the real time, not the last tick of an older one.
  useEffect(() => setNow(Date.now()), [focusUntil]);
  useEffect(() => {
    if (focusUntil <= now) return;
    const left = focusUntil - now;
    const next = left % MIN || MIN;
    const timer = setTimeout(() => setNow(Date.now()), Math.min(next, left) + 30);
    return () => clearTimeout(timer);
  }, [focusUntil, now]);
  return now;
}

export interface CompanionView {
  on: boolean;
  /** The resting pill's content and size; undefined leaves the island's own. */
  idle: ReactNode | undefined;
  idleSize: Size | undefined;
  notice: ReactNode;
  noticeSize: Size;
  card: ReactNode;
  tools: ReactNode;
}

export function useCompanion(opts: {
  controller: IslandController;
  dispatch: Dispatch<IslandEvent>;
  reduced: boolean;
  playing: boolean;
  sessions: readonly AgentSession[];
  usage: readonly AgentUsage[];
  events: readonly CalendarEvent[];
}): CompanionView {
  const { controller, dispatch, reduced, playing, sessions, usage, events } = opts;
  const t = useT();
  const c = t.companion;
  const settings = useSettings().companion;
  const on = settings.enabled;
  const lang = useLang();

  // What it learned about you, from the history kept on this PC.
  const [learned, setLearned] = useState<Learned>(() => learn([]));
  useEffect(() => {
    if (!on) return;
    const read = () => getHistory(14).then((h) => setLearned(learn(h))).catch(() => {});
    read();
    const timer = setInterval(read, LEARN_EVERY_MS);
    return () => clearInterval(timer);
  }, [on]);
  const persona = (): Persona => (settings.pet.persona === "auto" ? autoPersona(learned, new Date().getHours(), false) : settings.pet.persona);
  /** The pet's own words, in its personality. */
  const quip = (what: Say, vars?: Record<string, string | number>) => line(what, persona(), lang, vars);

  useEffect(() => (on ? startCompanionRuntime() : undefined), [on]);
  const runtime = useCompanionRuntime();
  const focusUntil = on ? (runtime.status?.focusUntil ?? 0) : 0;
  const now = useFocusClock(focusUntil);
  const focusing = focusUntil > now;
  const mood = useMood(on, playing, sessions, focusing);

  // Focus mode: system and music peeks stay quiet; agents, meetings and the companion still speak.
  useEffect(() => {
    if (!focusing) return;
    controller.setPeekFilter((id) => !id.startsWith(SYSTEM_PEEK_PREFIX) && !id.startsWith("media:"));
    return () => controller.setPeekFilter(null);
  }, [focusing, controller]);

  // What it says.
  const [notice, setNotice] = useState<Notice | null>(null);
  const say = useCallback(
    (n: Notice) => {
      setNotice(n);
      controller.showPeek(COMPANION_PEEK, n.ms);
    },
    [controller],
  );
  const hush = () => dispatch({ type: "peek.expire", id: COMPANION_PEEK });
  const answer = (call: Promise<CompanionStatus>) => {
    call.then(setCompanionStatus).catch(() => {});
    hush();
  };

  /** Opens the card on one of its panes. */
  const openCard = (pane: CardPane) => {
    setCardPane(pane);
    hush();
    dispatch({ type: "press" });
    dispatch({ type: "tab.select", tab: "companion" });
  };

  useListen(on, onMoment, (moment: CompanionMoment) => {
    const nowMs = Date.now();
    const m = c.moments;
    switch (moment) {
      case "morning": {
        const today = dateKey(new Date(nowMs));
        const meetings = events.filter((e) => !e.allDay && e.start > nowMs && dateKey(new Date(e.start)) === today);
        say({
          key: "moment:morning",
          mood: "idle",
          title: m.morning,
          text: meetings.length ? m.meetings(meetings.length, time(meetings[0].start)) : m.fresh,
          ms: NUDGE_MS,
          buttons: [
            { label: m.later, run: hush },
            { label: c.focus(25), main: true, run: () => answer(focusCompanion(25)) },
          ],
        });
        return;
      }
      case "late":
      case "windDown":
      case "bedtime": {
        const [key, title, text] =
          moment === "late" ? ["moment:late", m.late(time(nowMs)), m.lateText] : moment === "windDown" ? ["moment:wind", m.windDown, m.windDownText] : ["moment:bed", m.bedtime, m.bedtimeText];
        // Before the night: any unsaved work in an editor is named first.
        getUnsaved()
          .catch(() => [] as string[])
          .then((apps) => {
            const counts = new Map<string, number>();
            for (const a of apps) counts.set(a, (counts.get(a) ?? 0) + 1);
            const unsaved = [...counts].map(([app, n]) => c.unsaved.files(n, app)).join(", ");
            say({ key, mood: unsaved ? "attention" : "sleep", title, text: unsaved ? c.unsaved.text(unsaved) : text, ms: NUDGE_MS });
          });
        return;
      }
      case "nightLight":
        say({
          key: "moment:nightlight",
          mood: "sleep",
          title: m.nightLight,
          text: m.nightLightText,
          ms: NUDGE_MS,
          buttons: [
            { label: m.later, run: hush },
            { label: m.nightLightOpen, main: true, run: () => { openNightLight().catch(() => {}); hush(); } },
          ],
        });
        return;
      case "summary":
        getHistory(1)
          .then(([day]) => {
            // The last day kept may be an older one: only today is summed up.
            if (!day || day.date !== dateKey(new Date()) || day.focusMs < 15 * MIN) return;
            const top = Object.entries(day.apps)
              .filter(([a]) => a !== "other")
              .sort((a, b) => b[1] - a[1])[0];
            say({
              key: "moment:summary",
              mood: "done",
              title: m.summary(formatSpan(day.focusMs)),
              text: [m.summaryCounts(day.breaks, day.focusSessions, day.agentTasks), top ? m.mostly(appName(top[0])) : null].filter(Boolean).join(" · "),
              ms: NUDGE_MS,
              buttons: [
                { label: m.later, run: hush },
                { label: m.seeWeek, main: true, run: () => openCard("week") },
              ],
            });
          })
          .catch(() => {});
        return;
      case "weekly":
        say({
          key: "moment:weekly",
          mood: "done",
          title: m.weekly,
          text: m.weeklyText,
          ms: REMINDER_MS,
          buttons: [
            { label: m.later, run: hush },
            { label: m.openReview, main: true, run: () => openCard("week") },
          ],
        });
        return;
    }
  });

  // Claude's week passed another ten percent.
  useListen(on && settings.weeklySteps, onClaudeStep, (s) => {
    say({
      key: `claude-step:${s.step}`,
      mood: s.step >= 80 ? "attention" : "working",
      title: quip("limitStep", { n: s.step }) ?? c.usage.step(s.step),
      text: s.estimated ? c.usage.stepEstimated(Math.round(s.pct)) : c.usage.stepExact(Math.round(s.pct)),
      ms: INFO_MS + 3000,
    });
  });

  useListen(on, onDistraction, (d) => {
    say({
      key: `distraction:${Date.now()}`,
      mood: "break",
      title: quip("distraction", { n: d.minutes, app: d.what }) ?? c.distraction.title,
      text: c.distraction.text(d.minutes, d.what),
      ms: NUDGE_MS,
      buttons: [
        { label: c.distraction.fine, run: hush },
        { label: c.focus(25), main: true, run: () => answer(focusCompanion(25)) },
      ],
    });
  });

  useListen(on, onHealth, (h) => {
    const words = c.health[h.kind];
    // A busy processor or graphics card: the pet looks strained.
    say({ key: `health:${h.kind}`, mood: h.kind === "cpu" || h.kind === "gpu" ? "hungry" : "attention", title: words.title, text: words.text(h.value), ms: INFO_MS + 3000 });
  });

  // How the pet feels about what you are doing; strong feelings are said out loud.
  const [feeling, setFeeling] = useState<Feeling | null>(null);
  useEffect(() => {
    if (on) getFeeling().then(setFeeling).catch(() => {});
  }, [on]);
  useListen(on, onFeeling, (f) => {
    setFeeling(f);
    if (f === "crying" || f === "angry" || f === "sad" || f === "tired" || f === "proud") {
      const words = c.feelings[f];
      say({ key: `feeling:${f}`, mood: f, title: words.title, text: words.text, ms: INFO_MS + 3000 });
    }
  });

  // The pet looks back at the day: little real work so far.
  useListen(on, onDrift, (d) => {
    say({ key: "drift", mood: "strict", title: c.drift.title, text: c.drift.text(formatSpan(d.workMin * MIN), formatSpan(d.activeMin * MIN)), ms: INFO_MS + 4000 });
  });

  useListen(on, onDownloadDone, (d) => {
    say({ key: "download", mood: "done", title: c.download.title, text: c.download.text(d.name, size(d.bytes)), ms: INFO_MS });
  });

  useListen(on, onExportDone, (e) => {
    say({ key: "export", mood: "done", title: c.exported.title(e.app), text: c.exported.text(e.minutes), ms: INFO_MS + 5000 });
  });

  useListen(on, onSlowConnection, (s) => {
    say({ key: "network", mood: "attention", title: c.network.slow, text: c.network.slowText(s.pingMs ?? 0, s.lost), ms: INFO_MS });
  });

  // A meeting about to start: a word two minutes before, with its link.
  const announcedMeetings = useRef(new Set<string>());
  // Bumped once a meeting is announced: the next one is planned right away.
  const [meetingsSaid, setMeetingsSaid] = useState(0);
  useEffect(() => {
    if (!on) return;
    const nowMs = Date.now();
    const next = events
      .filter((e) => !e.allDay && e.start - MEETING_PREP_MS > nowMs && !announcedMeetings.current.has(e.id))
      .sort((a, b) => a.start - b.start)[0];
    if (!next) return;
    const wait = next.start - MEETING_PREP_MS - nowMs;
    // Far off: look again in a few hours rather than holding a long timer.
    if (wait > 6 * 3_600_000) {
      const later = setTimeout(() => setMeetingsSaid((n) => n + 1), 3 * 3_600_000);
      return () => clearTimeout(later);
    }
    const timer = setTimeout(() => {
      announcedMeetings.current.add(next.id);
      setMeetingsSaid((n) => n + 1);
      say({
        key: `meeting:${next.id}`,
        mood: "attention",
        title: c.meeting.title,
        text: next.title || c.meeting.untitled,
        ms: NUDGE_MS,
        buttons: next.join ? [{ label: c.meeting.later, run: hush }, { label: c.meeting.join, main: true, run: () => { openLink(next.join!).catch(() => {}); hush(); } }] : undefined,
      });
    }, wait);
    return () => clearTimeout(timer);
  }, [on, events, say, c, meetingsSaid]);

  // Agent tasks finished today, for the summaries.
  const agentStates = useRef(new Map<string, string>());
  useEffect(() => {
    const before = agentStates.current;
    const after = new Map(sessions.map((s) => [s.id, s.state]));
    if (on) {
      for (const [id, state] of after) {
        const was = before.get(id);
        if (state === "done" && was !== undefined && was !== "done") companionAgentDone().catch(() => {});
      }
    }
    agentStates.current = after;
  }, [on, sessions]);

  useListen(on, onCompanionNudge, (n) => {
    const words = c.nudges[n.kind];
    say({
      key: `nudge:${Date.now()}`,
      mood: "break",
      title: quip("nudge", { n: Math.max(1, Math.round(n.streakMs / MIN)) }) ?? words.title,
      text: `${words.text} · ${c.streak(Math.max(1, Math.round(n.streakMs / MIN)))}`,
      ms: NUDGE_MS,
      buttons: [
        { label: c.snooze30, run: () => answer(snoozeCompanion(30)) },
        { label: c.snooze60, run: () => answer(snoozeCompanion(60)) },
        { label: c.snoozeDay, run: () => answer(snoozeCompanion(0)) },
        { label: c.done, main: true, run: () => answer(companionBreakDone()) },
      ],
    });
  });

  useListen(on, onReminder, (r) => {
    refreshCompanion();
    const later = (minutes: number) => {
      addReminder(r.text, Date.now() + minutes * MIN).then(setReminderList).catch(() => {});
      hush();
    };
    say({
      key: `reminder:${r.id}`,
      mood: "attention",
      title: r.text,
      text: c.reminder.title,
      ms: REMINDER_MS,
      buttons: [
        { label: c.reminder.later10, run: () => later(10) },
        { label: c.reminder.later60, run: () => later(60) },
        { label: c.done, main: true, run: hush },
      ],
    });
  });

  useListen(on, onFocusDone, (d) => {
    refreshCompanion();
    say({
      key: `focus:${Date.now()}`,
      mood: "done",
      title: quip("focusDone") ?? c.focusDone.title(d.minutes),
      text: c.focusDone.text(d.sessionsToday),
      ms: NUDGE_MS,
      buttons: [
        { label: c.focusDone.again, run: () => answer(focusCompanion(25)) },
        { label: c.focusDone.rest, main: true, run: () => answer(companionBreakDone()) },
      ],
    });
  });

  useListen(on, onNetwork, (n) => {
    say(
      n.online
        ? { key: "network", mood: "done", title: c.network.back, text: c.network.backText(formatSpan(Math.max(n.downMs, MIN))), ms: INFO_MS }
        : { key: "network", mood: "attention", title: c.network.down, text: c.network.downText, ms: INFO_MS },
    );
  });

  // AI limits getting close: said once per level and per limit window.
  const announced = useRef(new Set<string>());
  // Several limits crossing at once are said one after the other.
  const [nextAlert, setNextAlert] = useState(0);
  useEffect(() => {
    if (!on || !settings.usageAlerts) return;
    const alert: UsageAlert | undefined = usageAlerts(usage, announced.current)[0];
    if (!alert) return;
    announced.current.add(alert.key);
    const name = t.agents.name(alert.agent);
    const parts = [alert.resetsAt ? c.usage.resets(time(alert.resetsAt * 1000)) : null, alert.fullIn ? c.usage.fullIn(alert.fullIn) : null].filter(Boolean);
    say({
      key: `usage:${alert.key}`,
      mood: alert.level >= 95 ? "attention" : "break",
      title: c.usage.alert(name, Math.round(alert.used), alert.minutes === 300 ? c.usage.fiveHours : c.usage.week),
      text: parts.join(" · ") || c.usage.slowDown,
      ms: INFO_MS + 3000,
    });
    const after = setTimeout(() => setNextAlert((n) => n + 1), INFO_MS + 3500);
    return () => clearTimeout(after);
  }, [on, settings.usageAlerts, usage, say, c, t.agents, nextAlert]);

  // An agent left waiting: it rings again, a few times, while you are elsewhere.
  const waitingSince = sessions
    .filter((s) => s.state === "waiting" || s.state === "question")
    .map((s) => s.since)
    .sort((a, b) => a - b)[0];
  useEffect(() => {
    if (!on || !settings.agentReminders || waitingSince === undefined) return;
    const timers = AGENT_RINGS_MIN.map((m) => waitingSince + m * MIN - Date.now())
      .filter((wait) => wait > 0)
      .map((wait) => setTimeout(() => agentSound("waiting").catch(() => {}), wait));
    return () => timers.forEach(clearTimeout);
  }, [on, settings.agentReminders, waitingSince]);

  const pcLive = usePcLive(on);
  const [activityIndex, setActivityIndex] = useState(0);
  const activities = liveActivities(pcLive, events, Date.now());
  const activity: LiveActivity | undefined = activities[activityIndex % Math.max(1, activities.length)];

  if (!on) return { on, idle: undefined, idleSize: undefined, notice: null, noticeSize: noticeSize(null), card: null, tools: null };

  const minutesLeft = focusing ? Math.ceil((focusUntil - now) / MIN) : 0;
  const awake = runtime.awake.on;
  // Nothing else going on: it mirrors the work in front of you.
  const busy = runtime.activity?.category;
  // Strong feelings show over everything but an agent asking for you.
  const strong = feeling === "crying" || feeling === "angry";
  const felt: PetMood | null = feeling && feeling !== "calm" ? feeling : null;
  const petMood: PetMood =
    strong && mood !== "attention"
      ? (feeling as PetMood)
      : mood !== "chill"
        ? PET_MOOD[mood]
        : felt ?? (busy === "code" || busy === "ai" ? "working" : busy === "video" || busy === "design" ? "cool" : busy === "meeting" ? "focus" : "idle");
  const pill = settings.pet.pill;
  const petShown = pill === "always" || (pill === "news" && petMood !== "idle" && petMood !== "sleep");
  const capturing = !!pcLive && (pcLive.camera || pcLive.mic);
  const extras = (focusing ? PILL_FOCUS_EXTRA : 0) + (awake ? PILL_AWAKE_EXTRA : 0) + (activity ? PILL_ACTIVITY_EXTRA : 0) + (capturing ? PILL_DOT_EXTRA : 0);
  // Scrolling over the pill switches between live activities.
  const switchActivity = (e: React.WheelEvent) => {
    if (activities.length < 2) return;
    e.stopPropagation();
    setActivityIndex((i) => (i + (e.deltaY > 0 ? 1 : activities.length - 1)) % activities.length);
  };
  const idle =
    petShown || extras ? (
      <div className="companion-idle" onWheel={switchActivity}>
        {petShown && <Pet kind={settings.pet.kind} theme={settings.pet.theme} mood={petMood} still={reduced} tempo={settings.pet.tempo} frame="tight" className="companion-pill-pet" />}
        <IdleClock />
        {focusing && <span className="companion-pill-focus">{minutesLeft}′</span>}
        {awake && <AwakeGlyph />}
        {activity && <ActivityChip activity={activity} more={activities.length - 1} />}
        {capturing && <CaptureDots camera={pcLive!.camera} mic={pcLive!.mic} />}
      </div>
    ) : undefined;
  const idleSize: Size | undefined = idle ? [(petShown ? PILL[0] : 124) + extras, PILL[1], PILL[2]] : undefined;
  return {
    on,
    idle,
    idleSize,
    notice: notice && <CompanionNotice notice={notice} pet={settings.pet} reduced={reduced} />,
    noticeSize: noticeSize(notice),
    card: <CompanionCard mood={petMood} reduced={reduced} usage={usage} learned={learned} persona={persona()} />,
    tools: <ToolsPanel />,
  };
}

/** The PC's live look for the pill: downloads, exports, camera and mic. */
function usePcLive(on: boolean): PcLive | null {
  const [live, setLive] = useState<PcLive | null>(null);
  useEffect(() => {
    if (!on) return;
    let alive = true;
    const look = () => getPcLive().then((l) => alive && setLive(l)).catch(() => {});
    look();
    const id = setInterval(look, LIVE_EVERY_MS);
    return () => {
      alive = false;
      clearInterval(id);
    };
  }, [on]);
  return on ? live : null;
}

/** One live activity on the right of the pill: a ring and a few words. */
function ActivityChip({ activity, more }: { activity: LiveActivity; more: number }) {
  const t = useT().companion.live;
  // A meeting counts down every second.
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (activity.kind !== "meeting") return;
    const id = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(id);
  }, [activity.kind]);
  const label =
    activity.kind === "export" ? t.export(activity.app, activity.minutes) : activity.kind === "download" ? t.download(activity.name, rate(activity.bps), activity.count) : t.meeting(activity.title, countdown(activity.startsAt - now));
  const short = activity.kind === "export" ? `${activity.minutes}′` : activity.kind === "download" ? rate(activity.bps) : countdown(activity.startsAt - now);
  return (
    <span key={activity.key} className={`companion-live companion-live--${activity.kind}`} title={more ? `${label} · ${t.scroll}` : label} aria-label={label}>
      <svg className="companion-live-ring" width="16" height="16" viewBox="0 0 20 20" aria-hidden="true">
        <circle cx="10" cy="10" r="7.5" fill="none" stroke="currentColor" strokeOpacity="0.25" strokeWidth="2.5" />
        <circle cx="10" cy="10" r="7.5" fill="none" stroke="currentColor" strokeWidth="2.5" strokeLinecap="round" strokeDasharray="14 47" />
      </svg>
      <span className="companion-live-text">{short}</span>
      {more > 0 && <span className="companion-live-more">+{more}</span>}
    </span>
  );
}

/** Green: the camera is on. Orange: the microphone is on. Like a phone's privacy dots. */
function CaptureDots({ camera, mic }: { camera: boolean; mic: boolean }) {
  const t = useT().companion.live;
  return (
    <span className="companion-dots" title={camera && mic ? t.both : camera ? t.camera : t.mic}>
      {camera && <span className="companion-dot companion-dot--camera" />}
      {mic && <span className="companion-dot companion-dot--mic" />}
    </span>
  );
}

/** A small cup: the PC is kept awake. */
export function AwakeGlyph() {
  return (
    <svg className="companion-pill-awake" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" aria-hidden="true">
      <path d="M4 9h13v5a5 5 0 0 1-5 5H9a5 5 0 0 1-5-5V9Zm13 1.5h1.5a2.5 2.5 0 0 1 0 5H17M8 3.5v2m4-2v2" />
    </svg>
  );
}
