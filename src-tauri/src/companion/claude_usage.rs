//! How much of Claude's limits you have used, even between status line
//! readings. Claude Code keeps a transcript of each session (JSONL files in
//! `<claude dir>/projects`); each answer carries its token counts. Those
//! numbers, and only those (never a message's text), are added up over the
//! last five hours and the last week.
//!
//! Tokens are not a percentage: whenever the status line gives the exact
//! share used (`agents`), the tokens it took are remembered as a ratio, and
//! later counts are turned into an estimated share with it. Ratios and the
//! weekly step last announced are kept in `companion-claude.json`.
//!
//! The companion's thread rescans at most every `RESCAN_MS`, reading only
//! what was appended to each file since the last scan.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

use crate::agents::{self, UsageWindow};

pub const USAGE_EVENT: &str = "companion://claude-usage";
pub const STEP_EVENT: &str = "companion://claude-step";

const FILE: &str = "companion-claude.json";
const RESCAN_MS: u64 = 60_000;
const FIVE_HOURS_MS: u64 = 5 * 3_600_000;
const WEEK_MS: u64 = 7 * 24 * 3_600_000;
/// Files untouched for longer hold nothing of the last week.
const FILE_AGE: Duration = Duration::from_secs(8 * 24 * 3600);
/// A status line reading this recent is the exact share.
const FRESH_MS: u64 = 10 * 60_000;
/// Below this share, a ratio is mostly rounding: not calibrated on.
const MIN_CALIBRATION_PCT: f64 = 1.0;
/// Subagents' transcripts sit a few folders below a project's.
const MAX_DEPTH: usize = 4;

/// One limit's window. Mirrors `ClaudeUsageWindow` in `src/ipc/claudeUsage.ts`.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    /// Weighted tokens used in the window.
    pub tokens: u64,
    /// The share used (0 to 100): exact when the status line spoke lately,
    /// else estimated from the tokens once calibrated, else unknown.
    pub pct: Option<f64>,
    pub estimated: bool,
    /// When the limit starts again (seconds since 1970), if Claude said.
    pub resets_at: Option<u64>,
}

/// Mirrors `ClaudeUsage` in `src/ipc/claudeUsage.ts`.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeUsage {
    pub five_hour: Window,
    pub week: Window,
    /// A fresh status line reading gave the shares.
    pub exact: bool,
}

/// The week's share passed a new ten. Mirrors `ClaudeStep` in `src/ipc/claudeUsage.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeStep {
    pub step: u32,
    pub pct: f64,
    pub estimated: bool,
}

/// What is kept between starts.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Saved {
    /// Weighted tokens per percent of each limit.
    ratio_five_hour: Option<f64>,
    ratio_week: Option<f64>,
    /// The last weekly step announced, and the week it belongs to (its reset).
    step: u32,
    step_week: Option<u64>,
}

/// The token counts of one answer, as a transcript line has them.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Tokens {
    input_tokens: u64,
    output_tokens: u64,
    cache_creation_input_tokens: u64,
    cache_read_input_tokens: u64,
}

/// Only these fields are read; serde passes over the rest (the text) without keeping it.
#[derive(Deserialize)]
struct Line {
    timestamp: Option<String>,
    message: Option<Message>,
}

#[derive(Deserialize)]
struct Message {
    id: Option<String>,
    model: Option<String>,
    usage: Option<Tokens>,
}

/// Cache reads cost about a tenth of fresh input against the limits.
fn weighted(t: &Tokens) -> u64 {
    t.input_tokens
        + t.output_tokens
        + t.cache_creation_input_tokens
        + t.cache_read_input_tokens / 10
}

/// One answer: when (ms since 1970) and its weighted tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Entry {
    at: u64,
    tokens: u64,
}

/// An answer's id and entry from a transcript line, if it is one.
fn parse_line(line: &[u8]) -> Option<(String, Entry)> {
    // Cheap test first: most lines (prompts, tool results) carry no usage.
    if !contains(line, b"\"usage\"") {
        return None;
    }
    let line: Line = serde_json::from_slice(line).ok()?;
    let message = line.message?;
    if message.model.as_deref() == Some("<synthetic>") {
        return None;
    }
    let at = chrono::DateTime::parse_from_rfc3339(&line.timestamp?)
        .ok()?
        .timestamp_millis();
    let tokens = weighted(&message.usage?);
    Some((
        message.id?,
        Entry {
            at: u64::try_from(at).ok()?,
            tokens,
        },
    ))
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// Adds an answer once: Claude Code writes an answer on several lines (as it
/// streams, or again in a resumed session), the latest counts being the fullest.
fn merge(seen: &mut HashMap<String, Entry>, id: String, entry: Entry) {
    seen.entry(id)
        .and_modify(|e| {
            e.tokens = e.tokens.max(entry.tokens);
            e.at = e.at.min(entry.at);
        })
        .or_insert(entry);
}

/// Tokens of the answers since `from` (ms since 1970).
fn sum_since(entries: &[Entry], from: u64) -> u64 {
    entries
        .iter()
        .filter(|e| e.at >= from)
        .map(|e| e.tokens)
        .sum()
}

/// Where a window of `span` starts: from Claude's reset when it is ahead
/// (the limit's own window), else the last `span` (rolling).
fn window_start(now: u64, span: u64, resets_at: Option<u64>) -> u64 {
    match resets_at.map(|s| s * 1000) {
        Some(reset) if reset > now && reset.saturating_sub(span) <= now => reset - span,
        _ => now.saturating_sub(span),
    }
}

/// The step to announce when `pct` reached a new ten above `last`.
fn next_step(last: u32, pct: f64) -> Option<u32> {
    if !pct.is_finite() || pct < 10.0 {
        return None;
    }
    let step = ((pct / 10.0).floor() as u32 * 10).min(100);
    (step > last).then_some(step)
}

/// Whether the steps start over: a new week (another reset), or, with no
/// reset known, a share fallen far below the last step.
fn new_week(saved: Option<u64>, now: Option<u64>, last: u32, pct: f64) -> bool {
    match (saved, now) {
        (Some(a), Some(b)) => a != b,
        (_, None) => pct + 30.0 < f64::from(last),
        (None, Some(_)) => false,
    }
}

/// One limit as the status line last gave it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Exact {
    used: f64,
    resets_at: Option<u64>,
}

/// The status line's reading: when, and the five-hour and weekly limits.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Reading {
    updated: u64,
    five_hour: Option<Exact>,
    week: Option<Exact>,
}

impl Reading {
    fn from_agents(updated: u64, windows: &[UsageWindow]) -> Reading {
        // The first of each length: a weekly spend limit comes after the seven-day one.
        let find = |minutes: u32| {
            windows
                .iter()
                .find(|w| w.minutes == minutes)
                .map(|w| Exact {
                    used: w.used,
                    resets_at: w.resets_at,
                })
        };
        Reading {
            updated,
            five_hour: find(300),
            week: find(10080),
        }
    }

    fn fresh(&self, now: u64) -> bool {
        now.saturating_sub(self.updated) < FRESH_MS
    }
}

/// A reset still ahead (a past one says nothing of the window now).
fn ahead(exact: Option<Exact>, now: u64) -> Option<u64> {
    exact.and_then(|e| e.resets_at).filter(|&s| s * 1000 > now)
}

fn window(
    entries: &[Entry],
    exact: Option<Exact>,
    fresh: bool,
    ratio: Option<f64>,
    span: u64,
    now: u64,
) -> Window {
    let resets_at = ahead(exact, now);
    let tokens = sum_since(entries, window_start(now, span, resets_at));
    let (pct, estimated) = match (exact.filter(|_| fresh), ratio) {
        (Some(e), _) => (Some(e.used), false),
        (None, Some(r)) if r > 0.0 => (Some(tokens as f64 / r), true),
        _ => (None, false),
    };
    Window {
        tokens,
        pct,
        estimated,
        resets_at,
    }
}

fn build(entries: &[Entry], reading: &Reading, saved: &Saved, now: u64) -> ClaudeUsage {
    let fresh = reading.fresh(now);
    ClaudeUsage {
        five_hour: window(
            entries,
            reading.five_hour,
            fresh,
            saved.ratio_five_hour,
            FIVE_HOURS_MS,
            now,
        ),
        week: window(entries, reading.week, fresh, saved.ratio_week, WEEK_MS, now),
        exact: fresh && (reading.five_hour.is_some() || reading.week.is_some()),
    }
}

/// Learns tokens per percent from a fresh reading; true when a ratio moved
/// enough to be worth saving.
fn calibrate(usage: &ClaudeUsage, reading: &Reading, saved: &mut Saved, now: u64) -> bool {
    if !reading.fresh(now) {
        return false;
    }
    let mut changed = false;
    for (exact, win, ratio) in [
        (
            reading.five_hour,
            &usage.five_hour,
            &mut saved.ratio_five_hour,
        ),
        (reading.week, &usage.week, &mut saved.ratio_week),
    ] {
        let Some(exact) = exact.filter(|e| e.used >= MIN_CALIBRATION_PCT) else {
            continue;
        };
        if win.tokens == 0 {
            continue;
        }
        let new = win.tokens as f64 / exact.used;
        if ratio.is_none_or(|old| (new - old).abs() > old * 0.02) {
            *ratio = Some(new);
            changed = true;
        }
    }
    changed
}

/// Tokens per percent from a share the user read in the Claude app: None
/// when the share says too little (under `MIN_CALIBRATION_PCT`, over 100,
/// not a number) or nothing was counted to divide.
fn manual_ratio(tokens: u64, pct: Option<f64>) -> Option<f64> {
    let pct = pct.filter(|p| p.is_finite() && (MIN_CALIBRATION_PCT..=100.0).contains(p))?;
    (tokens > 0).then(|| tokens as f64 / pct)
}

/// Sets the ratios from the shares the user typed; true when one was set.
/// A later fresh status line reading still wins, and recalibrates.
fn calibrate_manually(
    usage: &ClaudeUsage,
    five_hour: Option<f64>,
    week: Option<f64>,
    saved: &mut Saved,
) -> bool {
    let mut changed = false;
    for (ratio, new) in [
        (
            &mut saved.ratio_five_hour,
            manual_ratio(usage.five_hour.tokens, five_hour),
        ),
        (&mut saved.ratio_week, manual_ratio(usage.week.tokens, week)),
    ] {
        if let Some(new) = new {
            *ratio = Some(new);
            changed = true;
        }
    }
    changed
}

/// The answers counted at the last scan, for the command.
static ENTRIES: LazyLock<Mutex<Vec<Entry>>> = LazyLock::new(Mutex::default);
static SAVED: LazyLock<Mutex<Saved>> = LazyLock::new(Mutex::default);

fn saved() -> std::sync::MutexGuard<'static, Saved> {
    SAVED.lock().unwrap_or_else(|e| e.into_inner())
}

fn path(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_config_dir().ok().map(|dir| dir.join(FILE))
}

/// Reads the ratios and the last step, once, at start.
pub fn load(app: &AppHandle) {
    let Some(text) = path(app).and_then(|p| std::fs::read_to_string(p).ok()) else {
        return;
    };
    match serde_json::from_str::<Saved>(&text) {
        Ok(s) => *saved() = s,
        Err(e) => log::warn!("could not read the Claude usage calibration: {e}"),
    }
}

fn save(app: &AppHandle, s: &Saved) {
    let result = (|| -> Result<(), String> {
        let path = path(app).ok_or("no config folder")?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let json = serde_json::to_string(s).map_err(|e| e.to_string())?;
        let temp = path.with_extension("json.tmp");
        std::fs::write(&temp, json).map_err(|e| e.to_string())?;
        std::fs::rename(&temp, &path).map_err(|e| e.to_string())
    })();
    if let Err(e) = result {
        log::warn!("could not save the Claude usage calibration: {e}");
    }
}

fn reading() -> Reading {
    agents::claude_reading()
        .map(|(updated, windows)| Reading::from_agents(updated, &windows))
        .unwrap_or_default()
}

/// The transcripts touched in the last `FILE_AGE`.
fn transcripts(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let oldest = SystemTime::now() - FILE_AGE;
    for entry in read.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_dir() {
            if depth < MAX_DEPTH {
                transcripts(&path, depth + 1, out);
            }
        } else if kind.is_file()
            && path.extension().is_some_and(|e| e == "jsonl")
            && entry
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|t| t >= oldest)
        {
            out.push(path);
        }
    }
}

/// Reads the whole lines appended since `offset`; the new offset. A file
/// that got shorter was rewritten: read again from the start.
fn read_appended(path: &Path, offset: u64, mut each: impl FnMut(&[u8])) -> std::io::Result<u64> {
    let mut file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    let offset = if len < offset { 0 } else { offset };
    if len == offset {
        return Ok(offset);
    }
    file.seek(SeekFrom::Start(offset))?;
    let mut reader = BufReader::with_capacity(64 * 1024, file.take(len - offset));
    let mut line = Vec::new();
    let mut at = offset;
    loop {
        line.clear();
        let n = reader.read_until(b'\n', &mut line)?;
        // The end, or a line still being written: read next time, whole.
        if n == 0 || line.last() != Some(&b'\n') {
            break;
        }
        at += n as u64;
        each(&line);
    }
    Ok(at)
}

/// The companion thread's scanner. Dropped while the companion is off.
#[derive(Default)]
pub struct Scanner {
    offsets: HashMap<PathBuf, u64>,
    seen: HashMap<String, Entry>,
    scanned_at: Option<u64>,
    sent: Option<ClaudeUsage>,
}

impl Scanner {
    fn scan(&mut self, app: &AppHandle, now: u64) {
        let Some(root) = agents::claude_dir(app).map(|d| d.join("projects")) else {
            return;
        };
        let mut files = Vec::new();
        transcripts(&root, 0, &mut files);
        self.offsets.retain(|p, _| files.contains(p));
        for path in files {
            let offset = self.offsets.get(&path).copied().unwrap_or(0);
            let seen = &mut self.seen;
            match read_appended(&path, offset, |line| {
                if let Some((id, entry)) = parse_line(line) {
                    merge(seen, id, entry);
                }
            }) {
                Ok(at) => {
                    self.offsets.insert(path, at);
                }
                Err(e) => log::debug!("could not read a Claude transcript: {e}"),
            }
        }
        let oldest = now.saturating_sub(WEEK_MS);
        self.seen.retain(|_, e| e.at >= oldest);
        *ENTRIES.lock().unwrap_or_else(|e| e.into_inner()) = self.seen.values().copied().collect();
    }

    /// Rescans when due, then calibrates, tells the island what changed and
    /// announces a new weekly step.
    pub fn tick(&mut self, app: &AppHandle, weekly_steps: bool, now: u64) {
        if self
            .scanned_at
            .is_some_and(|t| now.saturating_sub(t) < RESCAN_MS)
        {
            return;
        }
        self.scanned_at = Some(now);
        self.scan(app, now);

        let reading = reading();
        let entries = ENTRIES.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let mut s = saved().clone();
        let before = s.clone();
        let mut usage = build(&entries, &reading, &s, now);
        if calibrate(&usage, &reading, &mut s, now) {
            usage = build(&entries, &reading, &s, now);
        }

        if let Some(pct) = usage.week.pct {
            let week = usage.week.resets_at;
            if new_week(s.step_week, week, s.step, pct) {
                s.step = 0;
            }
            if week.is_some() {
                s.step_week = week;
            }
            if let Some(step) = next_step(s.step, pct) {
                s.step = step;
                // Off, steps are still followed: turned on, it does not
                // announce what is long past.
                if weekly_steps {
                    let event = ClaudeStep {
                        step,
                        pct,
                        estimated: usage.week.estimated,
                    };
                    let _ = app.emit(STEP_EVENT, event);
                }
            }
        }

        if s != before {
            save(app, &s);
            *saved() = s;
        }
        if self.sent.as_ref() != Some(&usage) {
            let _ = app.emit(USAGE_EVENT, &usage);
            self.sent = Some(usage);
        }
    }
}

/// Claude's usage now, from the last scan and the status line's last word.
#[tauri::command]
pub fn companion_claude_usage() -> ClaudeUsage {
    let entries = ENTRIES.lock().unwrap_or_else(|e| e.into_inner()).clone();
    build(&entries, &reading(), &saved(), super::now_ms())
}

/// Calibrates from the shares the Claude app shows (0 to 100; None or
/// under 1 % leaves that limit as it was), then returns the usage estimated
/// with the new ratios. Off the async runtime: the first scan may read a lot.
#[tauri::command]
pub async fn companion_claude_calibrate(
    app: AppHandle,
    five_hour: Option<f64>,
    week: Option<f64>,
) -> ClaudeUsage {
    tauri::async_runtime::spawn_blocking(move || calibrate_now(&app, five_hour, week))
        .await
        .unwrap_or_else(|_| companion_claude_usage())
}

fn calibrate_now(app: &AppHandle, five_hour: Option<f64>, week: Option<f64>) -> ClaudeUsage {
    let now = super::now_ms();
    let empty = ENTRIES.lock().unwrap_or_else(|e| e.into_inner()).is_empty();
    if empty {
        // The companion's thread has not scanned yet (or is off): scan once here.
        Scanner::default().scan(app, now);
    }
    let entries = ENTRIES.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut s = saved().clone();
    // Divided by the tokens of the windows as Claude counts them now.
    let counted = build(&entries, &Reading::default(), &s, now);
    if calibrate_manually(&counted, five_hour, week, &mut s) {
        save(app, &s);
        *saved() = s.clone();
    }
    let usage = build(&entries, &Reading::default(), &s, now);
    // A fresh status line reading stays what the island shows.
    if !reading().fresh(now) {
        let _ = app.emit(USAGE_EVENT, &usage);
    }
    usage
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000_000;
    const HOUR: u64 = 3_600_000;

    fn line(id: &str, at: &str, input: u64, output: u64, cache_read: u64) -> String {
        format!(
            r#"{{"type":"assistant","timestamp":"{at}","message":{{"id":"{id}","model":"claude-x","role":"assistant","content":[{{"type":"text","text":"secret words"}}],"usage":{{"input_tokens":{input},"output_tokens":{output},"cache_creation_input_tokens":5,"cache_read_input_tokens":{cache_read}}}}}}}"#
        )
    }

    #[test]
    fn weighs_cache_reads_at_a_tenth() {
        let t = Tokens {
            input_tokens: 100,
            output_tokens: 50,
            cache_creation_input_tokens: 20,
            cache_read_input_tokens: 1_000,
        };
        assert_eq!(weighted(&t), 270);
    }

    #[test]
    fn reads_only_answers_with_usage() {
        let (id, e) =
            parse_line(line("msg_1", "2026-11-19T10:00:00.000Z", 10, 20, 100).as_bytes()).unwrap();
        assert_eq!(id, "msg_1");
        assert_eq!(e.tokens, 10 + 20 + 5 + 10);
        assert_eq!(
            e.at,
            chrono::DateTime::parse_from_rfc3339("2026-11-19T10:00:00Z")
                .unwrap()
                .timestamp_millis() as u64
        );
        assert!(parse_line(br#"{"type":"user","message":{"content":"hi"}}"#).is_none());
        assert!(parse_line(b"not json \"usage\"").is_none());
        let synthetic =
            line("msg_2", "2026-11-19T10:00:00Z", 1, 1, 1).replace("claude-x", "<synthetic>");
        assert!(parse_line(synthetic.as_bytes()).is_none());
    }

    #[test]
    fn counts_an_answer_once() {
        let mut seen = HashMap::new();
        merge(&mut seen, "a".into(), Entry { at: 10, tokens: 5 });
        merge(&mut seen, "a".into(), Entry { at: 12, tokens: 50 });
        merge(&mut seen, "b".into(), Entry { at: 11, tokens: 7 });
        assert_eq!(seen["a"], Entry { at: 10, tokens: 50 });
        assert_eq!(seen.values().map(|e| e.tokens).sum::<u64>(), 57);
    }

    #[test]
    fn sums_rolling_or_from_the_reset() {
        let entries = [
            Entry {
                at: NOW - 6 * HOUR,
                tokens: 1,
            },
            Entry {
                at: NOW - 4 * HOUR,
                tokens: 10,
            },
            Entry {
                at: NOW - HOUR,
                tokens: 100,
            },
        ];
        assert_eq!(
            sum_since(&entries, window_start(NOW, FIVE_HOURS_MS, None)),
            110
        );
        // The limit resets in two hours: its window began three hours ago.
        let reset = (NOW + 2 * HOUR) / 1000;
        assert_eq!(
            sum_since(&entries, window_start(NOW, FIVE_HOURS_MS, Some(reset))),
            100
        );
        // A reset already past: rolling again.
        let past = (NOW - HOUR) / 1000;
        assert_eq!(
            window_start(NOW, FIVE_HOURS_MS, Some(past)),
            NOW - FIVE_HOURS_MS
        );
    }

    #[test]
    fn exact_then_calibrated_estimates() {
        let entries = [Entry {
            at: NOW - HOUR,
            tokens: 2_000,
        }];
        let reading = Reading {
            updated: NOW - 60_000,
            five_hour: Some(Exact {
                used: 20.0,
                resets_at: None,
            }),
            week: Some(Exact {
                used: 4.0,
                resets_at: None,
            }),
        };
        let mut saved = Saved::default();
        let usage = build(&entries, &reading, &saved, NOW);
        assert!(usage.exact && !usage.five_hour.estimated);
        assert_eq!(usage.five_hour.pct, Some(20.0));
        assert!(calibrate(&usage, &reading, &mut saved, NOW));
        assert_eq!(saved.ratio_five_hour, Some(100.0));
        assert_eq!(saved.ratio_week, Some(500.0));
        // Unchanged: nothing to save.
        assert!(!calibrate(&usage, &reading, &mut saved, NOW));

        // An hour later, the reading is stale: estimated from the tokens.
        let later = [
            entries[0],
            Entry {
                at: NOW + HOUR,
                tokens: 1_000,
            },
        ];
        let usage = build(&later, &reading, &saved, NOW + 2 * HOUR);
        assert!(!usage.exact && usage.five_hour.estimated);
        assert_eq!(usage.five_hour.pct, Some(30.0));
        assert_eq!(usage.week.pct, Some(6.0));
        assert!(!calibrate(&usage, &reading, &mut saved, NOW + 2 * HOUR));

        // Never calibrated, never heard: unknown.
        let usage = build(&later, &Reading::default(), &Saved::default(), NOW);
        assert_eq!((usage.week.pct, usage.week.estimated), (None, false));
        assert_eq!(usage.week.tokens, 3_000);
    }

    #[test]
    fn calibrates_from_shares_typed_by_hand() {
        assert_eq!(manual_ratio(2_000, Some(20.0)), Some(100.0));
        assert_eq!(manual_ratio(2_000, Some(100.0)), Some(20.0));
        // Too small, too big, not a number, nothing counted: no ratio.
        assert_eq!(manual_ratio(2_000, Some(0.5)), None);
        assert_eq!(manual_ratio(2_000, Some(101.0)), None);
        assert_eq!(manual_ratio(2_000, Some(f64::NAN)), None);
        assert_eq!(manual_ratio(0, Some(20.0)), None);
        assert_eq!(manual_ratio(2_000, None), None);

        let entries = [Entry {
            at: NOW - HOUR,
            tokens: 2_000,
        }];
        let mut saved = Saved {
            ratio_week: Some(7.0),
            ..Saved::default()
        };
        let counted = build(&entries, &Reading::default(), &saved, NOW);
        // Only the five-hour share given: the weekly ratio stays.
        assert!(calibrate_manually(&counted, Some(40.0), None, &mut saved));
        assert_eq!(saved.ratio_five_hour, Some(50.0));
        assert_eq!(saved.ratio_week, Some(7.0));
        assert!(!calibrate_manually(&counted, Some(0.2), None, &mut saved));
        let usage = build(&entries, &Reading::default(), &saved, NOW);
        assert_eq!(usage.five_hour.pct, Some(40.0));
        assert!(usage.five_hour.estimated && !usage.exact);
    }

    #[test]
    fn steps_by_tens_once_each() {
        assert_eq!(next_step(0, 9.9), None);
        assert_eq!(next_step(0, 10.0), Some(10));
        assert_eq!(next_step(10, 19.5), None);
        assert_eq!(next_step(10, 34.0), Some(30));
        assert_eq!(next_step(30, 31.0), None);
        assert_eq!(next_step(90, 130.0), Some(100));
        assert_eq!(next_step(100, 130.0), None);
        assert_eq!(next_step(0, f64::NAN), None);
    }

    #[test]
    fn a_new_week_starts_the_steps_over() {
        assert!(new_week(Some(1), Some(2), 50, 5.0));
        assert!(!new_week(Some(1), Some(1), 50, 5.0));
        assert!(!new_week(None, Some(1), 50, 45.0));
        // No reset known: only a big fall says a new week began.
        assert!(!new_week(Some(1), None, 50, 40.0));
        assert!(new_week(None, None, 50, 10.0));
    }

    #[test]
    fn reads_whole_appended_lines_only() {
        let dir = std::env::temp_dir().join(format!("quiera-claude-usage-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.jsonl");
        std::fs::write(&path, "one\ntwo\nhalf").unwrap();
        let mut lines = Vec::new();
        let at = read_appended(&path, 0, |l| lines.push(l.to_vec())).unwrap();
        assert_eq!(lines, [b"one\n".to_vec(), b"two\n".to_vec()]);
        assert_eq!(at, 8);
        std::fs::write(&path, "one\ntwo\nhalf done\n").unwrap();
        lines.clear();
        let at = read_appended(&path, at, |l| lines.push(l.to_vec())).unwrap();
        assert_eq!(lines, [b"half done\n".to_vec()]);
        // Rewritten shorter: from the start.
        std::fs::write(&path, "x\n").unwrap();
        lines.clear();
        assert_eq!(
            read_appended(&path, at, |l| lines.push(l.to_vec())).unwrap(),
            2
        );
        assert_eq!(lines, [b"x\n".to_vec()]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
