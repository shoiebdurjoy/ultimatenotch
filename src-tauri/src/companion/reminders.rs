//! Reminders: "in 20 min, call mom". Kept in `companion-reminders.json`
//! beside the settings, so a restart does not lose them; the companion's
//! thread wakes for the next one and the island announces it.

use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

const FILE: &str = "companion-reminders.json";
/// A reminder is a line, not a letter.
const MAX_TEXT_CHARS: usize = 200;
/// More than this is a to-do list, not reminders.
const MAX_REMINDERS: usize = 50;

/// Mirrors `Reminder` in `src/ipc/companion.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reminder {
    pub id: u64,
    pub text: String,
    /// When it is due (ms since 1970).
    pub at: u64,
    /// Comes back after it fires; absent in files from older versions.
    #[serde(default)]
    pub repeat: Repeat,
}

/// How a reminder comes back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Repeat {
    #[default]
    None,
    Daily,
    /// Monday to Friday.
    Weekdays,
    Weekly,
}

/// The next time a repeating reminder is due after `now`, at the same
/// local time of day; None when it does not repeat.
pub fn next_at(at: u64, repeat: Repeat, now: u64) -> Option<u64> {
    use chrono::{Datelike, Duration, Local, TimeZone, Weekday};
    let step = match repeat {
        Repeat::None => return None,
        Repeat::Daily | Repeat::Weekdays => Duration::days(1),
        Repeat::Weekly => Duration::weeks(1),
    };
    let mut next = Local.timestamp_millis_opt(at as i64).single()?;
    // Bounded: a reminder missed for years still settles in a few steps
    // per year skipped (at most ~400 for daily over a year).
    for _ in 0..2000 {
        next += step;
        let weekend = matches!(next.weekday(), Weekday::Sat | Weekday::Sun);
        if next.timestamp_millis() as u64 > now && !(repeat == Repeat::Weekdays && weekend) {
            return Some(next.timestamp_millis() as u64);
        }
    }
    None
}

static LIST: Mutex<Vec<Reminder>> = Mutex::new(Vec::new());

fn path(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_config_dir().ok().map(|dir| dir.join(FILE))
}

fn list() -> std::sync::MutexGuard<'static, Vec<Reminder>> {
    LIST.lock().unwrap_or_else(|e| e.into_inner())
}

/// Reads the saved reminders, once, at start. A file that cannot be read is ignored.
pub fn load(app: &AppHandle) {
    let Some(path) = path(app) else { return };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    match serde_json::from_str::<Vec<Reminder>>(&text) {
        Ok(saved) => *list() = saved,
        Err(e) => log::warn!("could not read the reminders: {e}"),
    }
}

/// Writes the list: a temporary file first, then over the old one.
fn save(app: &AppHandle, reminders: &[Reminder]) -> Result<(), String> {
    let path = path(app).ok_or("no config folder")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(reminders).map_err(|e| e.to_string())?;
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, json).map_err(|e| e.to_string())?;
    std::fs::rename(&temp, &path).map_err(|e| e.to_string())
}

/// Splits the list into what is due now and what waits, the soonest first.
fn split_due(all: Vec<Reminder>, now: u64) -> (Vec<Reminder>, Vec<Reminder>) {
    let (mut due, mut rest): (Vec<_>, Vec<_>) = all.into_iter().partition(|r| r.at <= now);
    due.sort_by_key(|r| r.at);
    rest.sort_by_key(|r| r.at);
    (due, rest)
}

/// Takes the reminders that are due, and saves what is left.
pub fn take_due(app: &AppHandle, now: u64) -> Vec<Reminder> {
    let mut guard = list();
    if !guard.iter().any(|r| r.at <= now) {
        return Vec::new();
    }
    let (due, mut rest) = split_due(std::mem::take(&mut *guard), now);
    // Repeating ones come back at their next time.
    for r in &due {
        if let Some(at) = next_at(r.at, r.repeat, now) {
            rest.push(Reminder { at, ..r.clone() });
        }
    }
    rest.sort_by_key(|r| r.at);
    *guard = rest;
    if let Err(e) = save(app, &guard) {
        log::warn!("could not save the reminders: {e}");
    }
    due
}

/// When the next one is due.
pub fn next_due() -> Option<u64> {
    list().iter().map(|r| r.at).min()
}

/// Adds one; the list it makes, soonest first.
#[cfg(test)]
fn add(all: &mut Vec<Reminder>, text: &str, at: u64, now: u64) -> Result<(), String> {
    add_repeating(all, text, at, Repeat::None, now)
}

fn add_repeating(
    all: &mut Vec<Reminder>,
    text: &str,
    at: u64,
    repeat: Repeat,
    now: u64,
) -> Result<(), String> {
    let text: String = text.trim().chars().take(MAX_TEXT_CHARS).collect();
    if text.is_empty() {
        return Err("a reminder needs some words".into());
    }
    if all.len() >= MAX_REMINDERS {
        return Err("too many reminders".into());
    }
    let id = all.iter().map(|r| r.id).max().unwrap_or(0).max(now) + 1;
    all.push(Reminder { id, text, at, repeat });
    all.sort_by_key(|r| r.at);
    Ok(())
}

#[tauri::command]
pub fn companion_reminders() -> Vec<Reminder> {
    list().clone()
}

#[tauri::command]
pub async fn companion_remind(
    app: AppHandle,
    text: String,
    at: u64,
    repeat: Option<Repeat>,
) -> Result<Vec<Reminder>, String> {
    // Saved under the lock: a fired reminder or another change is never
    // overwritten by an older copy of the list.
    let snapshot = {
        let mut guard = list();
        add_repeating(&mut guard, &text, at, repeat.unwrap_or_default(), super::now_ms())?;
        save(&app, &guard)?;
        guard.clone()
    };
    super::wake();
    Ok(snapshot)
}

#[tauri::command]
pub async fn companion_reminder_remove(app: AppHandle, id: u64) -> Result<Vec<Reminder>, String> {
    let mut guard = list();
    guard.retain(|r| r.id != id);
    save(&app, &guard)?;
    Ok(guard.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(id: u64, at: u64) -> Reminder {
        Reminder {
            id,
            text: format!("r{id}"),
            at,
            repeat: Repeat::None,
        }
    }

    #[test]
    fn repeating_reminders_come_back_at_the_same_time() {
        use chrono::{Datelike, Local, TimeZone, Weekday};
        // A Friday at 09:00 local.
        let friday = Local.with_ymd_and_hms(2026, 11, 27, 9, 0, 0).unwrap();
        let at = friday.timestamp_millis() as u64;
        let next = |repeat| {
            let ms = next_at(at, repeat, at).unwrap();
            Local.timestamp_millis_opt(ms as i64).unwrap()
        };
        assert_eq!(next(Repeat::Daily).weekday(), Weekday::Sat);
        assert_eq!(next(Repeat::Weekdays).weekday(), Weekday::Mon, "skips the weekend");
        assert_eq!(next(Repeat::Weekly).weekday(), Weekday::Fri);
        assert_eq!(next(Repeat::Daily).format("%H:%M").to_string(), "09:00");
        assert_eq!(next_at(at, Repeat::None, at), None);
        // Missed for a month: the next one is still ahead of now.
        let later = at + 30 * 86_400_000;
        assert!(next_at(at, Repeat::Daily, later).unwrap() > later);
    }

    #[test]
    fn splits_what_is_due_soonest_first() {
        let (due, rest) = split_due(vec![r(1, 30), r(2, 10), r(3, 50), r(4, 20)], 25);
        assert_eq!(due.iter().map(|x| x.id).collect::<Vec<_>>(), [2, 4]);
        assert_eq!(rest.iter().map(|x| x.id).collect::<Vec<_>>(), [1, 3]);
    }

    #[test]
    fn adds_trimmed_sorted_with_fresh_ids() {
        let mut all = Vec::new();
        add(&mut all, "  call mom  ", 500, 100).unwrap();
        add(&mut all, "stand up", 200, 100).unwrap();
        assert_eq!(all[0].text, "stand up");
        assert_eq!(all[1].text, "call mom");
        assert_ne!(all[0].id, all[1].id);
        assert!(add(&mut all, "   ", 300, 100).is_err());
    }

    #[test]
    fn caps_the_text_and_the_count() {
        let mut all = Vec::new();
        add(&mut all, &"x".repeat(500), 1, 0).unwrap();
        assert_eq!(all[0].text.chars().count(), MAX_TEXT_CHARS);
        for i in 1..MAX_REMINDERS {
            add(&mut all, "y", i as u64, 0).unwrap();
        }
        assert!(add(&mut all, "one too many", 9, 0).is_err());
    }
}
