//! The companion's memory of your days: focus, breaks, sessions, agent
//! tasks, late hours, and which apps had your time. Kept in
//! `companion-history.json` beside the settings (the last `KEEP_DAYS` days),
//! for the daily summary and the weekly review. Window titles are never kept:
//! only app names and minutes.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

const FILE: &str = "companion-history.json";
/// Two months of days; older ones are deleted on their own.
const KEEP_DAYS: usize = 60;
/// Apps kept per day; the rest add up under "other".
const MAX_APPS: usize = 12;
const OTHER: &str = "other";

/// One day. Mirrors `CompanionDay` in `src/ipc/companion.ts`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Day {
    /// "YYYY-MM-DD", local time.
    pub date: String,
    pub focus_ms: u64,
    pub breaks: u32,
    pub focus_sessions: u32,
    pub agent_tasks: u32,
    /// Minutes after midnight of the first and last activity.
    pub first_active: Option<u32>,
    pub last_active: Option<u32>,
    /// Time at the computer between midnight and 5 am.
    pub late_ms: u64,
    /// Time in the apps and sites you marked as distracting.
    pub distracting_ms: u64,
    /// Time per app (its program's name), the biggest ones.
    pub apps: BTreeMap<String, u64>,
    /// Active minutes in each hour of the day (24, local time): when you
    /// usually work, for the companion to learn your rhythm.
    pub hours: Vec<u32>,
    /// Minutes in distracting apps in each hour of the day (24).
    pub distract_hours: Vec<u32>,
    /// Nudges answered with "done", and snoozed.
    pub nudges_done: u32,
    pub nudges_snoozed: u32,
    /// What did not make a whole minute yet (active, distracting), carried to
    /// the next look. Not saved: a restart loses less than a minute.
    #[serde(skip)]
    carry_ms: [u64; 2],
}

static DAYS: Mutex<Vec<Day>> = Mutex::new(Vec::new());
static DIRTY: AtomicBool = AtomicBool::new(false);

fn days() -> std::sync::MutexGuard<'static, Vec<Day>> {
    DAYS.lock().unwrap_or_else(|e| e.into_inner())
}

fn path(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_config_dir().ok().map(|dir| dir.join(FILE))
}

pub fn load(app: &AppHandle) {
    let Some(path) = path(app) else { return };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    match serde_json::from_str::<Vec<Day>>(&text) {
        Ok(saved) => *days() = saved,
        Err(e) => log::warn!("could not read the companion's history: {e}"),
    }
}

/// Writes the history if it changed: a temporary file, then over the old one.
pub fn save(app: &AppHandle) {
    if !DIRTY.swap(false, Ordering::AcqRel) {
        return;
    }
    let Some(path) = path(app) else { return };
    // Copied out under the lock, written without it: the island's reads never wait on the disk.
    let json = serde_json::to_string(&*days());
    let result = (|| -> Result<(), String> {
        let json = json.map_err(|e| e.to_string())?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let temp = path.with_extension("json.tmp");
        std::fs::write(&temp, json).map_err(|e| e.to_string())?;
        std::fs::rename(&temp, &path).map_err(|e| e.to_string())
    })();
    if let Err(e) = result {
        log::warn!("could not save the companion's history: {e}");
        DIRTY.store(true, Ordering::Release);
    }
}

/// The day for `date`, added (and old days dropped) when it is new.
fn day_mut<'a>(all: &'a mut Vec<Day>, date: &str) -> &'a mut Day {
    if all.last().is_none_or(|d| d.date != date) {
        all.push(Day {
            date: date.to_owned(),
            ..Day::default()
        });
        let excess = all.len().saturating_sub(KEEP_DAYS);
        all.drain(..excess);
    }
    all.last_mut().expect("just pushed")
}

/// Keeps the biggest apps, adding the rest up under "other".
fn cap_apps(apps: &mut BTreeMap<String, u64>) {
    if apps.len() <= MAX_APPS {
        return;
    }
    let mut sorted: Vec<(String, u64)> = std::mem::take(apps).into_iter().collect();
    sorted.sort_by_key(|(_, ms)| std::cmp::Reverse(*ms));
    let rest: u64 = sorted.iter().skip(MAX_APPS - 1).map(|(_, ms)| ms).sum();
    *apps = sorted.into_iter().take(MAX_APPS - 1).collect();
    *apps.entry(OTHER.to_owned()).or_default() += rest;
}

/// Adds `ms` to the hour's minutes, carrying what is not a whole minute yet.
fn add_minutes(hours: &mut Vec<u32>, carry: &mut u64, hour: usize, ms: u64) {
    if hours.len() != 24 {
        hours.resize(24, 0);
    }
    let total = *carry + ms;
    hours[hour.min(23)] += (total / 60_000) as u32;
    *carry = total % 60_000;
}

/// What one look at the computer adds to today.
pub struct Sample<'a> {
    pub date: &'a str,
    pub minute: u32,
    /// Time at the computer since the last look (0 when away).
    pub active_ms: u64,
    pub app: Option<&'a str>,
    pub distracting: bool,
    /// The day's counts, as the tracker has them.
    pub focus_ms: u64,
    pub breaks: u32,
    pub focus_sessions: u32,
}

pub fn record(sample: &Sample) {
    let mut all = days();
    let day = day_mut(&mut all, sample.date);
    day.focus_ms = sample.focus_ms;
    day.breaks = sample.breaks;
    day.focus_sessions = sample.focus_sessions;
    if sample.active_ms > 0 {
        day.first_active.get_or_insert(sample.minute);
        day.last_active = Some(sample.minute);
        if sample.minute < 5 * 60 {
            day.late_ms += sample.active_ms;
        }
        let hour = (sample.minute / 60) as usize;
        add_minutes(&mut day.hours, &mut day.carry_ms[0], hour, sample.active_ms);
        if sample.distracting {
            day.distracting_ms += sample.active_ms;
            add_minutes(
                &mut day.distract_hours,
                &mut day.carry_ms[1],
                hour,
                sample.active_ms,
            );
        }
        if let Some(app) = sample.app {
            *day.apps.entry(app.to_owned()).or_default() += sample.active_ms;
            cap_apps(&mut day.apps);
        }
    }
    DIRTY.store(true, Ordering::Release);
}

/// An agent finished a task today.
pub fn agent_task(date: &str) {
    let mut all = days();
    day_mut(&mut all, date).agent_tasks += 1;
    DIRTY.store(true, Ordering::Release);
}

/// A nudge was answered: `done` (a break taken) or snoozed.
pub fn nudge_answered(date: &str, done: bool) {
    let mut all = days();
    let day = day_mut(&mut all, date);
    if done {
        day.nudges_done += 1;
    } else {
        day.nudges_snoozed += 1;
    }
    DIRTY.store(true, Ordering::Release);
}

/// Today's saved totals (focus ms, breaks, focus sessions), to carry them
/// across a restart instead of starting the day again from zero.
pub fn totals(date: &str) -> Option<(u64, u32, u32)> {
    let all = DAYS.lock().ok()?;
    all.iter()
        .find(|d| d.date == date)
        .map(|d| (d.focus_ms, d.breaks, d.focus_sessions))
}

/// The last `count` days, oldest first.
#[tauri::command]
pub fn companion_history(count: u32) -> Vec<Day> {
    let all = days();
    let from = all
        .len()
        .saturating_sub(count.min(KEEP_DAYS as u32) as usize);
    all[from..].to_vec()
}

/// An agent finished a task: counted for today's summary.
#[tauri::command]
pub fn companion_agent_done() {
    agent_task(&chrono::Local::now().format("%Y-%m-%d").to_string());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_a_day_once_and_keeps_only_recent_ones() {
        let mut all = Vec::new();
        day_mut(&mut all, "2026-11-19").breaks = 2;
        day_mut(&mut all, "2026-11-19").breaks += 1;
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].breaks, 3);
        for i in 0..KEEP_DAYS + 5 {
            day_mut(&mut all, &format!("day-{i}"));
        }
        assert_eq!(all.len(), KEEP_DAYS);
        assert_eq!(all.last().unwrap().date, format!("day-{}", KEEP_DAYS + 4));
    }

    #[test]
    fn reads_days_saved_before_the_hours_were_kept() {
        let old = r#"[{"date":"2026-11-18","focusMs":5,"apps":{"code":5}}]"#;
        let days: Vec<Day> = serde_json::from_str(old).unwrap();
        assert_eq!(days[0].focus_ms, 5);
        assert!(days[0].hours.is_empty() && days[0].distract_hours.is_empty());
        assert_eq!((days[0].nudges_done, days[0].nudges_snoozed), (0, 0));
    }

    #[test]
    fn counts_whole_minutes_per_hour() {
        let (mut hours, mut carry) = (Vec::new(), 0);
        // Three looks of 20 s at 9 am make a minute; the fourth carries on.
        for _ in 0..4 {
            add_minutes(&mut hours, &mut carry, 9, 20_000);
        }
        assert_eq!(hours.len(), 24);
        assert_eq!(hours[9], 1);
        assert_eq!(carry, 20_000);
        add_minutes(&mut hours, &mut carry, 10, 100_000);
        assert_eq!((hours[10], carry), (2, 0));
        assert_eq!(hours.iter().sum::<u32>(), 3);
    }

    #[test]
    fn folds_small_apps_into_other() {
        let mut apps: BTreeMap<String, u64> = (0..20)
            .map(|i| (format!("app{i}"), i as u64 * 10))
            .collect();
        let total: u64 = apps.values().sum();
        cap_apps(&mut apps);
        assert_eq!(apps.len(), MAX_APPS);
        assert_eq!(apps.values().sum::<u64>(), total);
        assert!(apps.contains_key("app19") && apps.contains_key(OTHER));
    }
}
