//! The companion's care: how long you have worked without a real break, how
//! much you focused today, and a gentle nudge (stretch, water, eyes) when a
//! stretch of work runs long.
//!
//! One light thread wakes every `TICK` while the companion is on, and parks
//! for good while it is off. Nudges never come during a fullscreen app,
//! Windows' Do not disturb, or while the camera or microphone is in use
//! (a meeting, a recording), and can be snoozed.
//!
//! The same thread ends focus sessions and fires reminders on time (it
//! sleeps until the next one, at most `TICK`). Keep awake has its own tiny
//! thread (`awake`), and the network is watched through Windows' events.

pub mod activity;
pub mod awake;
pub mod claude_usage;
pub mod cleaner;
pub mod feeling;
mod health;
pub mod history;
mod moments;
pub mod pcwatch;
pub use pcwatch::gpu_reader;
pub mod reminders;
pub mod unsaved;

use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::thread::Thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::{Datelike, Local, TimeZone, Timelike};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::{platform, settings, system};

pub const NUDGE_EVENT: &str = "companion://nudge";
pub const FOCUS_EVENT: &str = "companion://focus";
pub const REMINDER_EVENT: &str = "companion://reminder";
pub const NETWORK_EVENT: &str = "companion://network";
pub const MOMENT_EVENT: &str = "companion://moment";
pub const DISTRACTION_EVENT: &str = "companion://distraction";
pub const HEALTH_EVENT: &str = "companion://health";
pub const DRIFT_EVENT: &str = "companion://drift";
pub const FEELING_EVENT: &str = "companion://feeling";

/// The pet's feeling now, for a window opened later.
static FEELING: std::sync::Mutex<Option<feeling::Feeling>> = std::sync::Mutex::new(None);

#[tauri::command]
pub fn companion_feeling() -> Option<feeling::Feeling> {
    FEELING.lock().ok().and_then(|f| *f)
}

/// A focus session is found on its own: this long in work apps, no distraction, no real break.
const DEEP_MS: u64 = 25 * 60_000;
/// A quick switch (a chat reply, a song) this short does not end it.
const DEEP_GAP_MS: u64 = 2 * 60_000;
/// When the pet looks back at the day: 11:00, 14:00, 17:00.
const DRIFT_HOURS: [u32; 3] = [11, 14, 17];
/// It speaks up when less than this share of your active time went to work.
const DRIFT_SHARE: f64 = 0.4;
const DRIFT_MIN_ACTIVE_MS: u64 = 90 * 60_000;

/// The day looked back on: the pet says you drifted. Mirrors `CompanionDrift` in `src/ipc/companion.ts`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Drift {
    work_min: u64,
    active_min: u64,
}

/// Whether an app counts as work for focus detection.
fn is_work(category: activity::Category) -> bool {
    use activity::Category::*;
    matches!(category, Code | Ai | Video | Design | Browser | Meeting)
}

/// The history is written this often (and when the companion turns off).
const SAVE_EVERY_MS: u64 = 5 * 60_000;
/// Leaving a distracting app this long ends its stretch.
const DISTRACTION_GAP_MS: u64 = 2 * 60_000;

/// "Still on purpose?" Mirrors `CompanionDistraction` in `src/ipc/companion.ts`.
#[derive(Debug, Clone, Serialize)]
struct Distraction {
    minutes: u64,
    /// The word it matched ("youtube").
    what: String,
}

/// The first distraction word found in the app's name or its window title.
fn distraction_in(words: &[String], app: &platform::ForegroundApp) -> Option<String> {
    let exe = app.exe.to_lowercase();
    let title = app.title.to_lowercase();
    words
        .iter()
        .map(|w| w.trim().to_lowercase())
        .find(|w| !w.is_empty() && (exe.contains(w.as_str()) || title.contains(w.as_str())))
}

/// The island's own program: clicking it is not a change of activity.
fn is_own_exe(exe: &str) -> bool {
    static OWN: LazyLock<Option<String>> = LazyLock::new(|| {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_lowercase()))
    });
    OWN.as_deref() == Some(exe.to_lowercase().as_str())
}

/// What the companion watches beyond breaks: the day's history and apps,
/// its moments, distractions and the PC's health. One look per tick.
#[derive(Default)]
struct Care {
    health: health::Health,
    moments: moments::Moments,
    last_look: Option<u64>,
    distraction_since: Option<u64>,
    distraction_seen: u64,
    saved_at: u64,
    /// Claude's usage from its transcripts, rescanned now and then.
    claude: claude_usage::Scanner,
    /// Automatic focus detection.
    deep_since: Option<u64>,
    last_work: u64,
    deep_counted: bool,
    /// Today's active and work time, for the pet's look back at the day.
    tally_date: String,
    active_today: u64,
    work_today: u64,
    drift_said: u8,
    feeling: Option<feeling::Feeling>,
    last_break_end: Option<u64>,
    was_away: bool,
}

impl Care {
    fn look(&mut self, app: &AppHandle, c: &settings::Companion, now: u64, idle: u64) {
        let active = idle < ACTIVE_IDLE_MS;
        let active_ms = if active {
            now.saturating_sub(self.last_look.unwrap_or(now))
                .min(2 * TICK.as_millis() as u64)
        } else {
            0
        };
        self.last_look = Some(now);
        let local = Local::now();
        let date = local.format("%Y-%m-%d").to_string();
        let minute = local.hour() * 60 + local.minute();
        let front = if active {
            platform::foreground_app()
        } else {
            None
        };
        // What kind of app is in front, announced when it changes.
        if let Some(f) = front.as_ref().filter(|f| !is_own_exe(&f.exe))
            && let Some(activity) = activity::update(&f.exe)
        {
            let _ = app.emit(activity::ACTIVITY_EVENT, activity);
        }
        let distraction = front
            .as_ref()
            .filter(|_| c.app_check)
            .and_then(|f| distraction_in(&c.distractions, f));

        // A long stretch in a distracting app: asked once, then again after another stretch.
        match &distraction {
            Some(what) if active => {
                self.distraction_seen = now;
                let since = *self.distraction_since.get_or_insert(now);
                let span = u64::from(c.app_check_minutes) * 60_000;
                if now.saturating_sub(since) >= span {
                    self.distraction_since = Some(now);
                    let event = Distraction {
                        minutes: span / 60_000,
                        what: what.clone(),
                    };
                    let _ = app.emit(DISTRACTION_EVENT, event);
                }
            }
            _ if now.saturating_sub(self.distraction_seen) > DISTRACTION_GAP_MS => {
                self.distraction_since = None;
            }
            _ => {}
        }

        let status = tracker().status(now);
        // Never write a smaller total over the saved one (a restart, a clock change).
        let (saved_focus, saved_breaks, saved_sessions) =
            history::totals(&date).unwrap_or_default();
        history::record(&history::Sample {
            date: &date,
            minute,
            active_ms,
            app: front.as_ref().map(|f| f.exe.as_str()),
            distracting: distraction.is_some(),
            focus_ms: status.focus_today_ms.max(saved_focus),
            breaks: status.breaks_today.max(saved_breaks),
            focus_sessions: status.focus_sessions.max(saved_sessions),
        });
        if now.saturating_sub(self.saved_at) >= SAVE_EVERY_MS {
            history::save(app);
            self.saved_at = now;
        }

        if active {
            let week = local.iso_week();
            let last = (local - chrono::Duration::days(7)).iso_week();
            let week = format!("{}-W{:02}", week.year(), week.week());
            let last_week = format!("{}-W{:02}", last.year(), last.week());
            // The night belongs to the evening it started: after midnight, yesterday.
            let night = if minute < 12 * 60 {
                (local - chrono::Duration::days(1))
                    .format("%Y-%m-%d")
                    .to_string()
            } else {
                date.clone()
            };
            let clock = moments::Clock {
                date: &date,
                night: &night,
                minute,
                weekday: local.weekday().num_days_from_monday(),
                week: &week,
                last_week: &last_week,
            };
            let wanted = moments::Wanted {
                greetings: c.greetings,
                summaries: c.summaries,
                bedtime: c.bedtime,
                night_light: c.night_light,
            };
            for moment in self.moments.due(&clock, &wanted) {
                let _ = app.emit(MOMENT_EVENT, moment);
            }
        }

        // Focus, found on its own: no button to press.
        let working = active
            && distraction.is_none()
            && front
                .as_ref()
                .is_some_and(|f| !is_own_exe(&f.exe) && is_work(activity::classify(&f.exe).1));
        if self.tally_date != date {
            self.tally_date = date.clone();
            self.active_today = 0;
            self.work_today = 0;
            self.drift_said = 0;
        }
        self.active_today += active_ms;
        if working {
            self.work_today += active_ms;
            self.last_work = now;
            let since = *self.deep_since.get_or_insert(now);
            if !self.deep_counted && now.saturating_sub(since) >= DEEP_MS {
                self.deep_counted = true;
                tracker().focus_sessions += 1;
            }
        } else if now.saturating_sub(self.last_work) > DEEP_GAP_MS {
            self.deep_since = None;
            self.deep_counted = false;
        }
        // How the pet feels about it all, said when it changes.
        if idle >= 5 * 60_000 {
            self.was_away = true;
        } else if self.was_away && active {
            self.was_away = false;
            self.last_break_end = Some(now);
        }
        let streak_ms = tracker().status(now).streak_ms;
        let felt = feeling::feel(feeling::Signals {
            distracted_ms: match (&distraction, self.distraction_since) {
                (Some(_), Some(since)) => now.saturating_sub(since),
                _ => 0,
            },
            streak_ms,
            deep_ms: self.deep_since.map_or(0, |s| now.saturating_sub(s)),
            since_break_ms: self.last_break_end.map(|t| now.saturating_sub(t)),
            idle_ms: idle,
            active_today_ms: self.active_today,
            work_today_ms: self.work_today,
            hour: local.hour(),
        });
        if self.feeling != Some(felt) {
            self.feeling = Some(felt);
            if let Ok(mut f) = FEELING.lock() {
                *f = Some(felt);
            }
            let _ = app.emit(FEELING_EVENT, felt);
        }

        // At 11, 14 and 17: little real work so far, the pet says so (once each).
        if let Some(slot) = DRIFT_HOURS.iter().position(|&h| local.hour() == h)
            && self.drift_said & (1 << slot) == 0
        {
            self.drift_said |= 1 << slot;
            if self.active_today >= DRIFT_MIN_ACTIVE_MS
                && (self.work_today as f64) < self.active_today as f64 * DRIFT_SHARE
            {
                let _ = app.emit(
                    DRIFT_EVENT,
                    Drift {
                        work_min: self.work_today / 60_000,
                        active_min: self.active_today / 60_000,
                    },
                );
            }
        }

        if c.health {
            let alerts = [
                platform::cpu_times().and_then(|t| self.health.cpu(now, t, c.cpu_high)),
                platform::memory_load().and_then(|m| self.health.memory(now, m, c.memory_high)),
                if self.health.disk_due(now) {
                    platform::system_disk_free().and_then(|f| self.health.disk(now, f))
                } else {
                    None
                },
            ];
            for alert in alerts.into_iter().flatten() {
                let _ = app.emit(HEALTH_EVENT, alert);
            }
        }
    }
}

/// After Windows says the network changed, it is read again this much later:
/// a reconnection often passes through "no internet" for a moment.
const NETWORK_SETTLE: Duration = Duration::from_secs(4);

/// How often the thread looks at the input clock.
const TICK: Duration = Duration::from_secs(20);
/// Input this recent counts as being at the computer.
const ACTIVE_IDLE_MS: u64 = 2 * 60_000;
/// Away this long is a real break: the stretch of work starts over.
const BREAK_MS: u64 = 5 * 60_000;
/// A nudge the moment did not suit is asked again this much later.
const DEFER_MS: u64 = 5 * 60_000;

/// What a nudge suggests; they take turns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Nudge {
    Stretch,
    Water,
    Eyes,
}

const NUDGES: [Nudge; 3] = [Nudge::Stretch, Nudge::Water, Nudge::Eyes];

/// A nudge sent to the island. Mirrors `CompanionNudge` in `src/ipc/companion.ts`.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
struct NudgeEvent {
    kind: Nudge,
    /// How long the stretch of work has lasted, in ms.
    streak_ms: u64,
}

/// What the companion card shows. Mirrors `CompanionStatus` in `src/ipc/companion.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// Time at the computer today, in ms.
    pub focus_today_ms: u64,
    /// The current stretch of work without a break, in ms (0 when away).
    pub streak_ms: u64,
    /// Nudges are held until then (ms since 1970); 0 when not snoozed.
    pub snoozed_until: u64,
    /// Breaks taken today (answered nudges, or real time away).
    pub breaks_today: u32,
    /// The focus session ends then (ms since 1970); 0 when none runs.
    pub focus_until: u64,
    /// Focus sessions finished today.
    pub focus_sessions: u32,
}

/// A focus session ended. Mirrors `CompanionFocusDone` in `src/ipc/companion.ts`.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
struct FocusDone {
    minutes: u64,
    sessions_today: u32,
}

/// The internet dropped or came back. Mirrors `CompanionNetwork` in `src/ipc/companion.ts`.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
struct NetworkChange {
    online: bool,
    /// When back online: how long it was down, in ms.
    down_ms: u64,
}

/// The bookkeeping, apart from any clock or system call so it can be tested.
#[derive(Debug, Default)]
struct Tracker {
    /// When the current stretch of work started (ms since 1970).
    streak_start: Option<u64>,
    /// The streak length at which the next nudge is due.
    next_due: u64,
    last_tick: Option<u64>,
    day: Option<u32>,
    focus_today: u64,
    breaks_today: u32,
    snoozed_until: u64,
    given: usize,
    focus_until: u64,
    focus_len: u64,
    focus_sessions: u32,
}

impl Tracker {
    /// One look at the input clock; returns a nudge when one is due (the
    /// caller decides whether the moment suits it).
    fn tick(&mut self, now: u64, idle: u64, day: u32, interval: u64) -> Option<Nudge> {
        if self.day != Some(day) {
            self.day = Some(day);
            self.focus_today = 0;
            self.breaks_today = 0;
            self.focus_sessions = 0;
        }
        let since_last = self.last_tick.map_or(0, |t| now.saturating_sub(t));
        self.last_tick = Some(now);

        if idle >= BREAK_MS {
            if self.streak_start.take().is_some() {
                self.breaks_today += 1;
            }
            return None;
        }
        if idle < ACTIVE_IDLE_MS {
            // A long gap (sleep, a stalled thread) is not counted as work.
            self.focus_today += since_last.min(2 * TICK.as_millis() as u64);
            if self.streak_start.is_none() {
                self.streak_start = Some(now.saturating_sub(idle));
                self.next_due = interval;
            }
        }
        let start = self.streak_start?;
        if now.saturating_sub(start) < self.next_due || now < self.snoozed_until {
            return None;
        }
        Some(NUDGES[self.given % NUDGES.len()])
    }

    /// A nudge was shown: the next one waits another interval.
    fn shown(&mut self, now: u64, interval: u64) {
        self.given += 1;
        let streak = self.streak_start.map_or(0, |s| now.saturating_sub(s));
        self.next_due = streak + interval;
    }

    /// The moment did not suit (a game, a meeting): asked again a bit later.
    fn deferred(&mut self, now: u64) {
        let Some(start) = self.streak_start else {
            return;
        };
        self.next_due = self.next_due.max(now.saturating_sub(start) + DEFER_MS);
    }

    /// "Done": a break taken, the stretch starts over.
    fn took_break(&mut self, now: u64, interval: u64) {
        self.streak_start = Some(now);
        self.next_due = interval;
        self.breaks_today += 1;
    }

    /// Starts a focus session of `minutes`; 0 ends the one running.
    fn focus(&mut self, now: u64, minutes: u32) {
        self.focus_len = u64::from(minutes) * 60_000;
        self.focus_until = if minutes == 0 {
            0
        } else {
            now + self.focus_len
        };
    }

    fn focusing(&self, now: u64) -> bool {
        self.focus_until > now
    }

    /// The session's length when it has just run out (counted once).
    fn focus_finished(&mut self, now: u64) -> Option<u64> {
        if self.focus_until == 0 || now < self.focus_until {
            return None;
        }
        self.focus_until = 0;
        self.focus_sessions += 1;
        Some(self.focus_len)
    }

    fn status(&self, now: u64) -> Status {
        Status {
            focus_today_ms: self.focus_today,
            streak_ms: self.streak_start.map_or(0, |s| now.saturating_sub(s)),
            snoozed_until: if self.snoozed_until > now {
                self.snoozed_until
            } else {
                0
            },
            breaks_today: self.breaks_today,
            focus_until: if self.focusing(now) {
                self.focus_until
            } else {
                0
            },
            focus_sessions: self.focus_sessions,
        }
    }
}

static TRACKER: LazyLock<Mutex<Tracker>> = LazyLock::new(Mutex::default);
static THREAD: OnceLock<Thread> = OnceLock::new();

fn tracker() -> std::sync::MutexGuard<'static, Tracker> {
    TRACKER.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn interval_ms() -> u64 {
    u64::from(settings::get().companion.nudge_minutes) * 60_000
}

/// Whether the moment suits a nudge: not over a game or a video, not in Do
/// not disturb, not in a call. Asked only when a nudge is due.
fn moment_suits() -> bool {
    !system::get_fullscreen() && !platform::notifications_quiet() && !platform::capture_in_use()
}

/// The internet as last announced: 0 unknown, 1 online, 2 offline.
static ONLINE: AtomicU8 = AtomicU8::new(0);
static DOWN_SINCE: AtomicU64 = AtomicU64::new(0);

/// Watches the network through Windows' own events: nothing runs between
/// changes. A change is announced once settled, and only with the companion on.
fn watch_network(app: &AppHandle) {
    ONLINE.store(
        if platform::internet_online() { 1 } else { 2 },
        Ordering::Relaxed,
    );
    let app = app.clone();
    platform::start_network_watch(move || {
        std::thread::sleep(NETWORK_SETTLE);
        let online = platform::internet_online();
        let (from, to) = if online { (2, 1) } else { (1, 2) };
        // One announcement per change, however many events Windows sends.
        if ONLINE
            .compare_exchange(from, to, Ordering::AcqRel, Ordering::Relaxed)
            .is_err()
        {
            if ONLINE.load(Ordering::Relaxed) == 0 {
                ONLINE.store(to, Ordering::Relaxed);
            }
            return;
        }
        let now = now_ms();
        let down_ms = if online {
            now.saturating_sub(DOWN_SINCE.load(Ordering::Relaxed))
        } else {
            DOWN_SINCE.store(now, Ordering::Relaxed);
            0
        };
        let companion = settings::get().companion;
        if companion.enabled && companion.network {
            let _ = app.emit(NETWORK_EVENT, NetworkChange { online, down_ms });
        }
    });
}

/// How long the thread may sleep: until the next focus end or reminder, at most `TICK`.
fn next_wait(now: u64) -> Duration {
    let focus = tracker().focus_until;
    let mut wait = TICK.as_millis() as u64;
    // Only what is still ahead: an overdue reminder held back by a
    // fullscreen game must not make the thread spin.
    for at in [Some(focus), reminders::next_due()]
        .into_iter()
        .flatten()
        .filter(|&at| at > now)
    {
        wait = wait.min(at.saturating_sub(now));
    }
    Duration::from_millis(wait.max(250))
}

pub fn start(app: &AppHandle) {
    reminders::load(app);
    history::load(app);
    // A restart keeps today's focus, breaks and sessions.
    if let Some((focus, breaks, sessions)) = history::totals(&today()) {
        let mut t = tracker();
        t.day = Some(Local::now().ordinal());
        t.focus_today = focus;
        t.breaks_today = breaks;
        t.focus_sessions = sessions;
    }
    claude_usage::load(app);
    watch_network(app);
    pcwatch::start(app);
    let app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("companion".into())
        .spawn(move || {
            platform::lower_thread_priority();
            let mut care = Care::default();
            loop {
                let companion = settings::get().companion;
                if !companion.enabled {
                    // Turned on again later, it starts afresh (a snooze holds).
                    {
                        let mut t = tracker();
                        let snoozed_until = t.snoozed_until;
                        *t = Tracker {
                            snoozed_until,
                            ..Tracker::default()
                        };
                    }
                    if awake::state().on {
                        awake::set(&app, None, now_ms());
                    }
                    history::save(&app);
                    activity::clear();
                    // Each moment stays said once a day, even across a toggle.
                    care = Care {
                        moments: std::mem::take(&mut care.moments),
                        ..Care::default()
                    };
                    // Woken by `wake` when the settings change.
                    std::thread::park();
                    continue;
                }
                let now = now_ms();
                let finished = tracker().focus_finished(now);
                if let Some(len) = finished {
                    let sessions_today = tracker().focus_sessions;
                    let done = FocusDone {
                        minutes: len / 60_000,
                        sessions_today,
                    };
                    if let Err(e) = app.emit(FOCUS_EVENT, done) {
                        log::warn!("could not end the focus session: {e}");
                    }
                }
                // Reminders wait out a fullscreen game or video: the island is hidden then.
                if !system::get_fullscreen() {
                    for reminder in reminders::take_due(&app, now) {
                        if let Err(e) = app.emit(REMINDER_EVENT, reminder) {
                            log::warn!("could not send a reminder: {e}");
                        }
                    }
                }
                if let Some(idle) = platform::input_idle_ms() {
                    let interval = interval_ms();
                    let due = tracker().tick(now, idle, Local::now().ordinal(), interval);
                    if let Some(nudge) = due
                        && companion.nudges
                    {
                        // Asked without the lock: these read the system, and
                        // the island's commands must never wait on them.
                        let suits = moment_suits();
                        let mut t = tracker();
                        // Deep focus is not interrupted: the nudge waits for its end.
                        let suits = suits && !t.focusing(now);
                        if suits {
                            t.shown(now, interval);
                            let event = NudgeEvent {
                                kind: nudge,
                                streak_ms: t.status(now).streak_ms,
                            };
                            drop(t);
                            if let Err(e) = app.emit(NUDGE_EVENT, event) {
                                log::warn!("could not send a nudge: {e}");
                            }
                        } else {
                            t.deferred(now);
                        }
                    }
                    care.look(&app, &companion, now, idle);
                }
                // At most once a minute; the first scan may read a lot, on this low-priority thread.
                care.claude.tick(&app, companion.weekly_steps, now_ms());
                std::thread::park_timeout(next_wait(now_ms()));
            }
        });
    match spawned {
        Ok(handle) => {
            let _ = THREAD.set(handle.thread().clone());
        }
        Err(e) => log::error!("could not start the companion: {e}"),
    }
}

/// The companion was turned on or off, or its settings changed.
pub fn wake() {
    if let Some(thread) = THREAD.get() {
        thread.unpark();
    }
}

#[tauri::command]
pub fn companion_status() -> Status {
    tracker().status(now_ms())
}

/// Holds nudges for `minutes`; 0 holds them for the rest of the day.
#[tauri::command]
pub fn companion_snooze(minutes: u32) -> Status {
    let now = now_ms();
    let until = if minutes == 0 {
        Local::now()
            .date_naive()
            .succ_opt()
            .and_then(|d| d.and_hms_opt(0, 0, 0))
            .and_then(|t| Local.from_local_datetime(&t).earliest())
            .map_or(now + 12 * 3_600_000, |t| t.timestamp_millis() as u64)
    } else {
        now + u64::from(minutes) * 60_000
    };
    history::nudge_answered(&today(), false);
    let mut t = tracker();
    t.snoozed_until = until;
    t.status(now)
}

fn today() -> String {
    Local::now().format("%Y-%m-%d").to_string()
}

/// Ends a snooze early.
#[tauri::command]
pub fn companion_unsnooze() -> Status {
    let mut t = tracker();
    t.snoozed_until = 0;
    t.status(now_ms())
}

/// The nudge was followed: a break taken.
#[tauri::command]
pub fn companion_break_done() -> Status {
    history::nudge_answered(&today(), true);
    let now = now_ms();
    let mut t = tracker();
    t.took_break(now, interval_ms());
    t.status(now)
}

/// Starts a focus session of `minutes` (0 ends the one running).
#[tauri::command]
pub fn companion_focus(minutes: u32) -> Status {
    let now = now_ms();
    let status = {
        let mut t = tracker();
        t.focus(now, minutes.min(240));
        t.status(now)
    };
    wake();
    status
}

/// Keeps the PC awake: None turns it off, Some(0) until turned off.
#[tauri::command]
pub fn companion_awake(app: AppHandle, minutes: Option<u32>) -> awake::AwakeState {
    awake::set(&app, minutes.map(|m| m.min(24 * 60)), now_ms())
}

#[tauri::command]
pub fn companion_awake_state() -> awake::AwakeState {
    awake::state()
}

/// Opens Windows' Night light settings (only that page).
#[tauri::command]
pub fn companion_night_light(app: AppHandle) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .open_url("ms-settings:nightlight", None::<&str>)
        .map_err(|e| e.to_string())
}

/// The quick note: plain text beside the settings, on this computer only.
const NOTE_FILE: &str = "companion-note.txt";
/// A scratchpad, not a document: longer text is cut.
const NOTE_MAX_CHARS: usize = 20_000;
/// Reads and writes of the note, one at a time: a save still in flight is
/// never raced by the next, and a read waits for it.
static NOTE_LOCK: Mutex<()> = Mutex::new(());

fn note_path(app: &AppHandle) -> Result<std::path::PathBuf, String> {
    app.path()
        .app_config_dir()
        .map(|dir| dir.join(NOTE_FILE))
        .map_err(|e| e.to_string())
}

/// The quick note; empty when there is none yet. Async: off the main thread.
#[tauri::command]
pub async fn companion_note_get(app: AppHandle) -> Result<String, String> {
    let _one_at_a_time = NOTE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    match std::fs::read_to_string(note_path(&app)?) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e.to_string()),
    }
}

/// Saves the quick note: to a temporary file first, then over the old one,
/// so a crash mid-write never leaves half a note.
#[tauri::command]
pub async fn companion_note_set(app: AppHandle, text: String) -> Result<(), String> {
    let path = note_path(&app)?;
    let text: String = text.chars().take(NOTE_MAX_CHARS).collect();
    let _one_at_a_time = NOTE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let temp = path.with_extension("txt.tmp");
    std::fs::write(&temp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&temp, &path).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: u64 = 60_000;
    const HOUR: u64 = 60 * MIN;
    const T0: u64 = 1_000_000_000_000;

    /// Works without pause from `from` to `to`, a tick every 20 s; the nudges given.
    fn work(t: &mut Tracker, from: u64, to: u64, interval: u64) -> Vec<(u64, Nudge)> {
        let mut out = Vec::new();
        let mut now = from;
        while now <= to {
            if let Some(n) = t.tick(now, 1_000, 1, interval) {
                t.shown(now, interval);
                out.push((now, n));
            }
            now += 20_000;
        }
        out
    }

    #[test]
    fn nudges_after_an_hour_of_work_then_every_hour() {
        let mut t = Tracker::default();
        let nudges = work(&mut t, T0, T0 + 2 * HOUR + MIN, HOUR);
        assert_eq!(nudges.len(), 2);
        assert!(nudges[0].0 >= T0 + HOUR - 1_000 && nudges[0].0 < T0 + HOUR + MIN);
        assert_eq!(nudges[0].1, Nudge::Stretch);
        assert_eq!(nudges[1].1, Nudge::Water);
    }

    #[test]
    fn a_real_break_starts_the_stretch_over() {
        let mut t = Tracker::default();
        work(&mut t, T0, T0 + 50 * MIN, HOUR);
        assert_eq!(t.tick(T0 + 56 * MIN, 6 * MIN, 1, HOUR), None);
        assert_eq!(t.status(T0 + 56 * MIN).streak_ms, 0);
        assert_eq!(t.status(T0 + 56 * MIN).breaks_today, 1);
        // Back at work: no nudge before a full hour more.
        assert!(work(&mut t, T0 + 57 * MIN, T0 + 115 * MIN, HOUR).is_empty());
    }

    #[test]
    fn a_short_pause_is_not_a_break() {
        let mut t = Tracker::default();
        work(&mut t, T0, T0 + 30 * MIN, HOUR);
        t.tick(T0 + 33 * MIN, 3 * MIN, 1, HOUR);
        assert!(t.status(T0 + 33 * MIN).streak_ms >= 33 * MIN - 1_000);
    }

    #[test]
    fn snoozed_nudges_wait() {
        let mut t = Tracker {
            snoozed_until: T0 + 2 * HOUR,
            ..Tracker::default()
        };
        let nudges = work(&mut t, T0, T0 + 2 * HOUR + MIN, HOUR);
        assert_eq!(nudges.len(), 1);
        assert!(nudges[0].0 >= T0 + 2 * HOUR);
    }

    #[test]
    fn a_deferred_nudge_comes_back_later() {
        let mut t = Tracker::default();
        work(&mut t, T0, T0 + 59 * MIN, HOUR);
        assert!(t.tick(T0 + HOUR, 1_000, 1, HOUR).is_some());
        t.deferred(T0 + HOUR);
        assert_eq!(t.tick(T0 + HOUR + 2 * MIN, 1_000, 1, HOUR), None);
        assert!(t.tick(T0 + HOUR + 5 * MIN, 1_000, 1, HOUR).is_some());
    }

    #[test]
    fn taking_the_break_resets_the_stretch() {
        let mut t = Tracker::default();
        work(&mut t, T0, T0 + HOUR, HOUR);
        t.took_break(T0 + HOUR, HOUR);
        assert_eq!(t.status(T0 + HOUR).streak_ms, 0);
        assert!(work(&mut t, T0 + HOUR, T0 + 2 * HOUR - MIN, HOUR).is_empty());
    }

    #[test]
    fn a_focus_session_ends_once_and_holds_nudges() {
        let mut t = Tracker::default();
        t.focus(T0, 25);
        assert!(t.focusing(T0 + 24 * MIN));
        assert_eq!(t.focus_finished(T0 + 24 * MIN), None);
        assert_eq!(t.focus_finished(T0 + 25 * MIN), Some(25 * MIN));
        assert_eq!(t.focus_finished(T0 + 26 * MIN), None);
        assert_eq!(t.status(T0 + 26 * MIN).focus_sessions, 1);
        assert_eq!(t.status(T0 + 26 * MIN).focus_until, 0);
        t.focus(T0, 50);
        t.focus(T0 + MIN, 0);
        assert!(!t.focusing(T0 + 2 * MIN));
    }

    #[test]
    fn finds_distractions_in_the_app_or_its_title() {
        let words = vec!["youtube".to_owned(), " ".to_owned(), "Steam".to_owned()];
        let front = |exe: &str, title: &str| platform::ForegroundApp {
            exe: exe.into(),
            title: title.into(),
        };
        assert_eq!(
            distraction_in(&words, &front("chrome", "Lofi - YouTube")),
            Some("youtube".into())
        );
        assert_eq!(
            distraction_in(&words, &front("steam", "")),
            Some("steam".into())
        );
        assert_eq!(distraction_in(&words, &front("Code", "main.rs")), None);
    }

    #[test]
    fn counts_focus_and_resets_it_each_day() {
        let mut t = Tracker::default();
        work(&mut t, T0, T0 + 10 * MIN, HOUR);
        let focus = t.status(T0 + 10 * MIN).focus_today_ms;
        assert!((10 * MIN - 20_000..=10 * MIN).contains(&focus), "{focus}");
        // A gap (sleep) is not counted as work.
        t.tick(T0 + 3 * HOUR, 1_000, 1, HOUR);
        assert!(t.status(T0 + 3 * HOUR).focus_today_ms <= focus + 40_000);
        // A new day.
        t.tick(T0 + 3 * HOUR + 20_000, 1_000, 2, HOUR);
        assert!(t.status(T0 + 3 * HOUR).focus_today_ms <= 20_000);
    }
}
