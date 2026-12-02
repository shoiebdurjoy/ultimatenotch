//! The download manager: files fetched over many connections at once, with
//! IDM's trick of dynamic segmentation. Each connection owns a byte range;
//! when one finishes, it takes over half of the largest range still left,
//! so every connection stays busy to the last byte and the end of a
//! download never crawls on a single connection. Bytes go straight to
//! their place in the file (positioned writes): no merge step afterwards.
//!
//! Progress is saved every two seconds, so pause, resume and even a restart
//! of the PC keep what was fetched. Streams (HLS, `.m3u8`) are fetched
//! part by part, many at once, and joined in order. Pages are searched for
//! their video and audio links.

use std::fs::{File, OpenOptions};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

#[cfg(windows)]
mod grabber;
use tauri::{AppHandle, Emitter, Manager};

pub const CHANGED_EVENT: &str = "downloads://changed";
const FILE: &str = "downloads.json";
/// Connections per file. Servers usually allow 8 to 16 at once.
const DEFAULT_CONNECTIONS: usize = 8;
const MAX_CONNECTIONS: usize = 16;
/// A range is split only when at least this much is left of it.
const MIN_SPLIT: u64 = 512 * 1024;
/// Downloads running at once; the rest wait in the queue.
const MAX_ACTIVE: usize = 3;
const CHUNK: usize = 64 * 1024;
pub(crate) const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Queued,
    Running,
    Paused,
    Done,
    Failed,
}

/// A byte range of the file: `[start, end)`, fetched up to `pos`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Segment {
    pub start: u64,
    pub end: u64,
    pub pos: u64,
}

impl Segment {
    pub fn left(&self) -> u64 {
        self.end.saturating_sub(self.pos)
    }
}

/// Mirrors `DownloadItem` in `src/ipc/downloads.ts`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: u64,
    pub url: String,
    pub name: String,
    pub path: String,
    pub size: Option<u64>,
    pub done: u64,
    /// Bytes a second, smoothed.
    pub speed: u64,
    pub connections: u8,
    pub state: State,
    pub error: Option<String>,
    pub hls: bool,
    /// A page whose video or audio yt-dlp fetches (any site it knows).
    #[serde(default)]
    pub page: bool,
    pub added: u64,
    #[serde(default)]
    segments: Vec<Segment>,
    /// Sent with every request: the browser's cookies, referrer and agent,
    /// so downloads behind a login work (from the browser extension).
    #[serde(default, skip_serializing)]
    headers: Vec<(String, String)>,
}

/// Only these headers are passed on from the browser.
const PASSED: [&str; 3] = ["cookie", "referer", "user-agent"];

/// The host a link points at, lowercase.
fn host_of(url: &str) -> Option<String> {
    tauri::Url::parse(url).ok()?.host_str().map(str::to_ascii_lowercase)
}

/// Whether the browser's cookies may go with a request to `url`: only to
/// the site they came from (the `Cookie-Host` the bridge records), and
/// only over HTTPS. A stream's CDN or another host never sees them.
pub fn cookie_allowed(url: &str, cookie_host: Option<&str>) -> bool {
    url.starts_with("https://") && cookie_host.is_some_and(|h| host_of(url).as_deref() == Some(h))
}

/// A GET with the download's headers.
fn get(agent: &ureq::Agent, url: &str, headers: &[(String, String)]) -> ureq::RequestBuilder<ureq::typestate::WithoutBody> {
    let cookie_host = headers.iter().find(|(k, _)| k == "Cookie-Host").map(|(_, v)| v.as_str());
    let mut req = agent.get(url);
    for (k, v) in headers {
        let name = k.to_ascii_lowercase();
        if !PASSED.contains(&name.as_str()) || (name == "cookie" && !cookie_allowed(url, cookie_host)) {
            continue;
        }
        req = req.header(k.as_str(), v.as_str());
    }
    req
}

struct Job {
    item: Mutex<Item>,
    stop: AtomicBool,
    fetched: AtomicU64,
}

impl Job {
    fn new(item: Item) -> Arc<Self> {
        Arc::new(Self { item: Mutex::new(item), stop: AtomicBool::new(false), fetched: AtomicU64::new(0) })
    }

    fn item(&self) -> std::sync::MutexGuard<'_, Item> {
        self.item.lock().unwrap_or_else(|e| e.into_inner())
    }
}

static JOBS: LazyLock<Mutex<Vec<Arc<Job>>>> = LazyLock::new(Mutex::default);
static APP: std::sync::OnceLock<AppHandle> = std::sync::OnceLock::new();

fn jobs() -> std::sync::MutexGuard<'static, Vec<Arc<Job>>> {
    JOBS.lock().unwrap_or_else(|e| e.into_inner())
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_body(Some(Duration::from_secs(30)))
        .user_agent(UA)
        .build()
        .into()
}

// ---- Dynamic segmentation (the heart of the speed) ----------------------

/// Splits the largest range left in two and returns the new half's index,
/// for an idle connection to take. None when nothing is worth splitting.
pub fn steal(segments: &mut Vec<Segment>) -> Option<usize> {
    let (i, seg) = segments.iter().enumerate().max_by_key(|(_, s)| s.left())?;
    if seg.left() < MIN_SPLIT {
        return None;
    }
    let mid = seg.pos + seg.left() / 2;
    let new = Segment { start: mid, end: seg.end, pos: mid };
    segments[i].end = mid;
    segments.push(new);
    Some(segments.len() - 1)
}

/// The first ranges of a file of `size` bytes over `n` connections.
pub fn initial_segments(size: u64, n: usize) -> Vec<Segment> {
    let n = n.max(1) as u64;
    let step = size.div_ceil(n).max(1);
    (0..n)
        .map(|i| (i * step, ((i + 1) * step).min(size)))
        .filter(|(s, e)| s < e)
        .map(|(start, end)| Segment { start, end, pos: start })
        .collect()
}

// ---- Names and paths ------------------------------------------------------

fn downloads_dir() -> PathBuf {
    std::env::var_os("USERPROFILE").map_or_else(std::env::temp_dir, |home| PathBuf::from(home).join("Downloads"))
}

/// A file name Windows accepts.
pub fn clean_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { '_' } else { c })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.').chars().take(180).collect::<String>();
    if trimmed.is_empty() { "download".into() } else { trimmed }
}

pub fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Some(b) = std::str::from_utf8(&bytes[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The name a server gives (`Content-Disposition`), else the URL's last part.
pub fn name_from(url: &str, disposition: Option<&str>) -> String {
    if let Some(d) = disposition {
        for part in d.split(';') {
            let part = part.trim();
            if let Some(v) = part.strip_prefix("filename*=UTF-8''") {
                return clean_name(&percent_decode(v));
            }
            if let Some(v) = part.strip_prefix("filename=") {
                return clean_name(v.trim_matches('"'));
            }
        }
    }
    let path = url.split(['?', '#']).next().unwrap_or(url);
    clean_name(&percent_decode(path.rsplit('/').find(|s| !s.is_empty()).unwrap_or("download")))
}

/// `name.ext`, or `name (2).ext` when taken.
pub fn free_path(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_owned(), format!(".{e}")),
        _ => (name.to_owned(), String::new()),
    };
    (2..).map(|n| dir.join(format!("{stem} ({n}){ext}"))).find(|p| !p.exists()).unwrap_or(first)
}

fn part_path(path: &Path) -> PathBuf {
    path.with_extension(format!("{}.part", path.extension().and_then(|e| e.to_str()).unwrap_or("bin")))
}

// ---- Positioned writes ------------------------------------------------------

#[cfg(windows)]
fn write_at(file: &File, buf: &[u8], offset: u64) -> std::io::Result<()> {
    use std::os::windows::fs::FileExt;
    let mut done = 0;
    while done < buf.len() {
        done += file.seek_write(&buf[done..], offset + done as u64)?;
    }
    Ok(())
}

#[cfg(unix)]
fn write_at(file: &File, buf: &[u8], offset: u64) -> std::io::Result<()> {
    use std::os::unix::fs::FileExt;
    file.write_all_at(buf, offset)
}

// ---- The engine ------------------------------------------------------------

/// What the server says about a URL: size, ranges, name.
fn probe(url: &str, headers: &[(String, String)]) -> Result<(Option<u64>, bool, String), String> {
    let resp = get(&agent(), url, headers)
        .header("Range", "bytes=0-0")
        .call()
        .map_err(|e| e.to_string())?;
    let headers = resp.headers();
    let disposition = headers.get("content-disposition").and_then(|v| v.to_str().ok()).map(str::to_owned);
    let ranged = resp.status().as_u16() == 206;
    let size = if ranged {
        headers
            .get("content-range")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.rsplit('/').next())
            .and_then(|v| v.parse().ok())
    } else {
        headers.get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok())
    };
    Ok((size, ranged, name_from(url, disposition.as_deref())))
}

/// One connection: fetches its range, then steals half of the largest one
/// left, until nothing is worth taking.
fn connection(job: &Job, file: &File, url: &str, mut index: usize) -> Result<(), String> {
    let agent = agent();
    let headers = job.item().headers.clone();
    loop {
        let (from, to) = {
            let item = job.item();
            let s = item.segments[index];
            (s.pos, s.end)
        };
        if from < to {
            let resp = get(&agent, url, &headers)
                .header("Range", &format!("bytes={from}-{}", to - 1))
                .call()
                .map_err(|e| e.to_string())?;
            let mut body = resp.into_body();
            let mut reader = body.as_reader();
            let mut buf = vec![0u8; CHUNK];
            loop {
                if job.stop.load(Ordering::Relaxed) {
                    return Ok(());
                }
                let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
                if n == 0 {
                    break;
                }
                // The range may have been split meanwhile: keep to its end.
                let (at, allowed) = {
                    let mut item = job.item();
                    let s = &mut item.segments[index];
                    let allowed = (n as u64).min(s.left()) as usize;
                    let at = s.pos;
                    s.pos += allowed as u64;
                    item.done += allowed as u64;
                    (at, allowed)
                };
                if allowed > 0 {
                    write_at(file, &buf[..allowed], at).map_err(|e| e.to_string())?;
                    job.fetched.fetch_add(allowed as u64, Ordering::Relaxed);
                }
                if allowed < n {
                    break;
                }
            }
        }
        match steal(&mut job.item().segments) {
            Some(next) => index = next,
            None => return Ok(()),
        }
    }
}

fn run_file(job: &Arc<Job>) -> Result<(), String> {
    let (url, path, headers) = {
        let item = job.item();
        (item.url.clone(), PathBuf::from(&item.path), item.headers.clone())
    };
    let (size, ranged, _) = probe(&url, &headers)?;
    let part = part_path(&path);
    let file = OpenOptions::new().create(true).write(true).truncate(false).open(&part).map_err(|e| e.to_string())?;
    match (size, ranged) {
        (Some(size), true) => {
            let count = {
                let mut item = job.item();
                item.size = Some(size);
                if item.segments.is_empty() || item.segments.iter().map(|s| s.end).max() != Some(size) {
                    item.segments = initial_segments(size, item.connections.max(1) as usize);
                    item.done = 0;
                }
                item.segments.len()
            };
            let _ = file.set_len(size);
            let errors: Vec<String> = std::thread::scope(|scope| {
                let handles: Vec<_> = (0..count)
                    .map(|i| {
                        let (file, url) = (&file, &url);
                        scope.spawn(move || connection(job, file, url, i))
                    })
                    .collect();
                handles.into_iter().filter_map(|h| h.join().ok().and_then(Result::err)).collect()
            });
            if job.stop.load(Ordering::Relaxed) {
                return Ok(());
            }
            let left: u64 = job.item().segments.iter().map(Segment::left).sum();
            if left > 0 {
                return Err(errors.into_iter().next().unwrap_or_else(|| "the server stopped sending".into()));
            }
        }
        _ => {
            // No ranges: one connection, from the start.
            let resp = get(&agent(), &url, &headers).call().map_err(|e| e.to_string())?;
            let mut body = resp.into_body();
            let mut reader = body.as_reader();
            let mut buf = vec![0u8; CHUNK];
            let mut at = 0u64;
            {
                let mut item = job.item();
                item.size = size;
                item.done = 0;
                item.connections = 1;
            }
            loop {
                if job.stop.load(Ordering::Relaxed) {
                    return Ok(());
                }
                let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
                if n == 0 {
                    break;
                }
                write_at(&file, &buf[..n], at).map_err(|e| e.to_string())?;
                at += n as u64;
                job.fetched.fetch_add(n as u64, Ordering::Relaxed);
                job.item().done = at;
            }
            let _ = file.set_len(at);
        }
    }
    drop(file);
    std::fs::rename(&part, &path).map_err(|e| e.to_string())
}

// ---- HLS streams -----------------------------------------------------------

/// A playlist's lines that name parts (or variants), made absolute.
pub fn playlist_uris(base: &str, text: &str) -> Vec<String> {
    let base = tauri::Url::parse(base).ok();
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| match &base {
            Some(b) => b.join(l).ok().map(|u| u.to_string()),
            None => Some(l.to_owned()),
        })
        .collect()
}

/// In a master playlist, the variant with the most bandwidth.
pub fn best_variant(base: &str, text: &str) -> Option<String> {
    let mut best: Option<(u64, String)> = None;
    let mut lines = text.lines().map(str::trim);
    while let Some(line) = lines.next() {
        if let Some(attrs) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            let bw = attrs
                .split(',')
                .find_map(|a| a.strip_prefix("BANDWIDTH="))
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            if let Some(uri) = lines.next()
                && let Some(full) = playlist_uris(base, uri).into_iter().next()
                && best.as_ref().is_none_or(|(b, _)| bw > *b)
            {
                best = Some((bw, full));
            }
        }
    }
    best.map(|(_, u)| u)
}

fn fetch_text(url: &str, headers: &[(String, String)]) -> Result<String, String> {
    let mut resp = get(&agent(), url, headers).call().map_err(|e| e.to_string())?;
    let mut text = String::new();
    resp.body_mut()
        .as_reader()
        .take(8 * 1024 * 1024)
        .read_to_string(&mut text)
        .map_err(|e| e.to_string())?;
    Ok(text)
}

fn run_hls(job: &Arc<Job>) -> Result<(), String> {
    use std::io::Write;
    let (url, path, workers, headers) = {
        let item = job.item();
        (item.url.clone(), PathBuf::from(&item.path), item.connections.max(1) as usize, item.headers.clone())
    };
    let mut playlist_url = url.clone();
    let mut text = fetch_text(&url, &headers)?;
    if text.contains("#EXT-X-STREAM-INF")
        && let Some(variant) = best_variant(&url, &text)
    {
        text = fetch_text(&variant, &headers)?;
        playlist_url = variant;
    }
    if text.lines().any(|l| l.starts_with("#EXT-X-KEY") && !l.contains("METHOD=NONE")) {
        return Err("this stream is encrypted (protected video): it cannot be saved".into());
    }
    let parts = playlist_uris(&playlist_url, &text);
    if parts.is_empty() {
        return Err("the stream lists no parts".into());
    }
    let total = parts.len();
    let next = AtomicU64::new(0);
    // Parts arrive out of order; each waits in this ordered map for its turn.
    let ready: Mutex<std::collections::BTreeMap<usize, Vec<u8>>> = Mutex::default();
    let mut out = File::create(&path).map_err(|e| e.to_string())?;
    let written = AtomicU64::new(0);
    let failure: Mutex<Option<String>> = Mutex::default();
    std::thread::scope(|scope| {
        for _ in 0..workers.min(total) {
            scope.spawn(|| {
                let agent = agent();
                loop {
                    if job.stop.load(Ordering::Relaxed) {
                        return;
                    }
                    let i = next.fetch_add(1, Ordering::Relaxed) as usize;
                    if i >= total {
                        return;
                    }
                    // Holds back while far ahead of the writer: memory stays bounded.
                    while i > written.load(Ordering::Relaxed) as usize + 64 && !job.stop.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    let mut data = Vec::new();
                    let got = get(&agent, &parts[i], &headers)
                        .call()
                        .map_err(|e| e.to_string())
                        .and_then(|mut r| r.body_mut().as_reader().read_to_end(&mut data).map_err(|e| e.to_string()));
                    match got {
                        Ok(n) => {
                            job.fetched.fetch_add(n as u64, Ordering::Relaxed);
                            ready.lock().unwrap_or_else(|e| e.into_inner()).insert(i, data);
                        }
                        Err(e) => {
                            *failure.lock().unwrap_or_else(|e| e.into_inner()) = Some(e);
                            job.stop.store(true, Ordering::Relaxed);
                            return;
                        }
                    }
                }
            });
        }
        // The writer: parts in order, as soon as each is ready.
        let mut at = 0usize;
        while at < total && !job.stop.load(Ordering::Relaxed) {
            let part = ready.lock().unwrap_or_else(|e| e.into_inner()).remove(&at);
            match part {
                Some(data) => {
                    if out.write_all(&data).is_err() {
                        job.stop.store(true, Ordering::Relaxed);
                        break;
                    }
                    at += 1;
                    written.store(at as u64, Ordering::Relaxed);
                    let mut item = job.item();
                    item.done = at as u64;
                    item.size = Some(total as u64);
                }
                None => std::thread::sleep(Duration::from_millis(15)),
            }
        }
    });
    if let Some(e) = failure.lock().unwrap_or_else(|e| e.into_inner()).take() {
        return Err(e);
    }
    Ok(())
}

// ---- Scheduling, events, persistence -----------------------------------------

fn snapshot() -> Vec<Item> {
    jobs().iter().map(|j| j.item().clone()).collect()
}

fn publish() {
    if let Some(app) = APP.get() {
        let _ = app.emit(CHANGED_EVENT, snapshot());
    }
}

fn save() {
    let Some(app) = APP.get() else { return };
    let Ok(dir) = app.path().app_config_dir() else { return };
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(json) = serde_json::to_string(&snapshot()) {
        let tmp = dir.join("downloads.json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(tmp, dir.join(FILE));
        }
    }
}

fn set_state(job: &Job, state: State, error: Option<String>) {
    let mut item = job.item();
    item.state = state;
    item.error = error;
    item.speed = 0;
}

/// Starts queued downloads while fewer than `MAX_ACTIVE` run.
fn schedule() {
    let list = jobs().clone();
    let running = list.iter().filter(|j| j.item().state == State::Running).count();
    let queued: Vec<_> = list.into_iter().filter(|j| j.item().state == State::Queued).collect();
    for job in queued.into_iter().take(MAX_ACTIVE.saturating_sub(running)) {
        job.stop.store(false, Ordering::Relaxed);
        set_state(&job, State::Running, None);
        std::thread::spawn(move || {
            let (hls, page) = { let i = job.item(); (i.hls, i.page) };
            let result = if page { run_page(&job) } else if hls { run_hls(&job) } else { run_file(&job) };
            let stopped = job.stop.load(Ordering::Relaxed);
            match result {
                Ok(()) if stopped => {
                    if job.item().state == State::Running {
                        set_state(&job, State::Paused, None);
                    }
                }
                Ok(()) => {
                    set_state(&job, State::Done, None);
                    let name = job.item().name.clone();
                    if let Some(app) = APP.get() {
                        crate::peeks::announce(app, crate::peeks::SystemPeek::DownloadDone { name });
                    }
                }
                Err(e) => set_state(&job, State::Failed, Some(e)),
            }
            save();
            publish();
            schedule();
        });
    }
    publish();
}

/// Speed and saving: a light tick while something downloads, idle otherwise.
fn start_ticker() {
    std::thread::spawn(|| {
        let mut last = Instant::now();
        let mut saved = Instant::now();
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let list = jobs().clone();
            let active: Vec<_> = list.iter().filter(|j| j.item().state == State::Running).collect();
            if active.is_empty() {
                last = Instant::now();
                continue;
            }
            let dt = last.elapsed().as_secs_f64().max(0.001);
            last = Instant::now();
            for job in active {
                let bytes = job.fetched.swap(0, Ordering::Relaxed);
                let mut item = job.item();
                let now = (bytes as f64 / dt) as u64;
                // Smoothed, so the number reads calmly.
                item.speed = if item.speed == 0 { now } else { (item.speed * 3 + now) / 4 };
            }
            publish();
            if saved.elapsed() > Duration::from_secs(2) {
                saved = Instant::now();
                save();
            }
        }
    });
}

pub fn start(app: &AppHandle) {
    let _ = APP.set(app.clone());
    if let Ok(dir) = app.path().app_config_dir()
        && let Ok(text) = std::fs::read_to_string(dir.join(FILE))
        && let Ok(items) = serde_json::from_str::<Vec<Item>>(&text)
    {
        let mut list = jobs();
        for mut item in items {
            // What ran when the app closed waits for a resume.
            if matches!(item.state, State::Running | State::Queued) {
                item.state = State::Paused;
            }
            item.speed = 0;
            list.push(Job::new(item));
        }
    }
    start_ticker();
}

fn find(id: u64) -> Option<Arc<Job>> {
    jobs().iter().find(|j| j.item().id == id).cloned()
}

// ---- Commands ----------------------------------------------------------------

#[tauri::command]
pub fn downloads_list() -> Vec<Item> {
    snapshot()
}

/// Adds a download; `connections` 1–16 (default 8).
#[tauri::command]
pub async fn downloads_add(url: String, connections: Option<u8>, name: Option<String>) -> Result<u64, String> {
    add(url, connections, name, Vec::new())
}

/// Adds a download with the browser's headers (the extension's bridge).
pub fn add(url: String, connections: Option<u8>, name: Option<String>, headers: Vec<(String, String)>) -> Result<u64, String> {
    let url = url.trim().to_owned();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("only http(s) links".into());
    }
    let hls = url.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase().ends_with(".m3u8");
    let chosen = match name.filter(|n| !n.trim().is_empty()) {
        Some(n) => clean_name(&n),
        None if hls => format!("{}.ts", name_from(&url, None).trim_end_matches(".m3u8")),
        None => probe(&url, &headers).map(|(_, _, n)| n).unwrap_or_else(|_| name_from(&url, None)),
    };
    let path = free_path(&downloads_dir(), &chosen);
    let id = now_ms();
    let item = Item {
        id,
        url,
        name: path.file_name().map_or(chosen.clone(), |n| n.to_string_lossy().into_owned()),
        path: path.to_string_lossy().into_owned(),
        size: None,
        done: 0,
        speed: 0,
        connections: connections.unwrap_or(DEFAULT_CONNECTIONS as u8).clamp(1, MAX_CONNECTIONS as u8),
        state: State::Queued,
        error: None,
        hls,
        page: false,
        added: now_ms(),
        segments: Vec::new(),
        headers,
    };
    jobs().insert(0, Job::new(item));
    schedule();
    save();
    Ok(id)
}

/// Adds the video or audio on a web page (YouTube, social sites, any
/// site yt-dlp knows): its name comes once it is known.
pub fn add_page(url: String) -> Result<u64, String> {
    let url = url.trim().to_owned();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("only http(s) links".into());
    }
    let host = clean_name(&host_of(&url).unwrap_or_else(|| "page".into()));
    // A free name, so removing an unfinished one never touches a file of the user's.
    let path = free_path(&downloads_dir(), &format!("{host} video"));
    let id = now_ms();
    let item = Item {
        id,
        url,
        name: format!("Video from {host}"),
        path: path.to_string_lossy().into_owned(),
        size: None,
        done: 0,
        speed: 0,
        connections: 1,
        state: State::Queued,
        error: None,
        hls: false,
        page: true,
        added: now_ms(),
        segments: Vec::new(),
        headers: Vec::new(),
    };
    jobs().insert(0, Job::new(item));
    schedule();
    save();
    Ok(id)
}

#[cfg(windows)]
fn run_page(job: &Arc<Job>) -> Result<(), String> {
    grabber::run(job)
}

#[cfg(not(windows))]
fn run_page(_job: &Arc<Job>) -> Result<(), String> {
    Err("page downloads need Windows for now".into())
}

#[tauri::command]
pub fn downloads_pause(id: u64) {
    if let Some(job) = find(id) {
        job.stop.store(true, Ordering::Relaxed);
        let mut item = job.item();
        if matches!(item.state, State::Running | State::Queued) {
            item.state = State::Paused;
            item.speed = 0;
        }
    }
    save();
    publish();
}

#[tauri::command]
pub fn downloads_resume(id: u64) {
    if let Some(job) = find(id) {
        let mut item = job.item();
        if matches!(item.state, State::Paused | State::Failed) {
            item.state = State::Queued;
            item.error = None;
        }
    }
    schedule();
}

/// Removes it from the list; `delete` also removes the file.
#[tauri::command]
pub fn downloads_remove(id: u64, delete: bool) {
    if let Some(job) = find(id) {
        job.stop.store(true, Ordering::Relaxed);
        let item = job.item().clone();
        let path = PathBuf::from(&item.path);
        if item.state != State::Done {
            let _ = std::fs::remove_file(part_path(&path));
        }
        if delete {
            let _ = std::fs::remove_file(path);
        }
    }
    jobs().retain(|j| j.item().id != id);
    save();
    publish();
}

/// Shows the file in Explorer.
#[tauri::command]
pub fn downloads_reveal(id: u64) {
    if let Some(job) = find(id) {
        let path = job.item().path.clone();
        let _ = std::process::Command::new("explorer").arg(format!("/select,{path}")).spawn();
    }
}

// ---- Finding media on a page ---------------------------------------------------

/// Mirrors `FoundMedia` in `src/ipc/downloads.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundMedia {
    pub url: String,
    /// "video", "audio" or "stream".
    pub kind: &'static str,
    pub name: String,
}

const VIDEO: [&str; 6] = [".mp4", ".webm", ".mov", ".mkv", ".m4v", ".avi"];
const AUDIO: [&str; 7] = [".mp3", ".m4a", ".aac", ".ogg", ".opus", ".wav", ".flac"];

fn media_kind(url: &str) -> Option<&'static str> {
    let path = url.split(['?', '#']).next()?.to_ascii_lowercase();
    if path.ends_with(".m3u8") {
        Some("stream")
    } else if VIDEO.iter().any(|e| path.ends_with(e)) {
        Some("video")
    } else if AUDIO.iter().any(|e| path.ends_with(e)) {
        Some("audio")
    } else {
        None
    }
}

/// Every video, audio or stream link in a page's HTML (and its scripts'
/// JSON), made absolute, without duplicates, streams and videos first.
pub fn media_in(page_url: &str, html: &str) -> Vec<FoundMedia> {
    let base = tauri::Url::parse(page_url).ok();
    let text = html.replace("\\/", "/").replace("\\u002F", "/").replace("&amp;", "&");
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for token in text.split(['"', '\'', ' ', '\n', '\r', '\t', '(', ')', '<', '>', ',']) {
        let token = token.trim().trim_end_matches(';');
        if token.len() < 5 || token.len() > 2048 {
            continue;
        }
        let Some(kind) = media_kind(token) else { continue };
        let absolute = match &base {
            Some(b) => match b.join(token) {
                Ok(u) if u.scheme() == "http" || u.scheme() == "https" => u.to_string(),
                _ => continue,
            },
            None if token.starts_with("http") => token.to_owned(),
            None => continue,
        };
        if seen.insert(absolute.clone()) {
            out.push(FoundMedia { name: name_from(&absolute, None), url: absolute, kind });
        }
    }
    out.sort_by_key(|m| match m.kind {
        "stream" => 0,
        "video" => 1,
        _ => 2,
    });
    out.truncate(40);
    out
}

/// Fetches a page and lists the media it links to. Sites that build their
/// players with scripts or protect their videos (YouTube, Netflix…) show
/// nothing here.
#[tauri::command]
pub async fn downloads_find(url: String) -> Result<Vec<FoundMedia>, String> {
    let url = url.trim().to_owned();
    if let Some(kind) = media_kind(&url) {
        return Ok(vec![FoundMedia { name: name_from(&url, None), url, kind }]);
    }
    let html = fetch_text(&url, &[])?;
    Ok(media_in(&url, &html))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_the_largest_range_and_keeps_them_disjoint() {
        let mut segs = initial_segments(10_000_000, 4);
        assert_eq!(segs.len(), 4);
        assert_eq!(segs[3].end, 10_000_000);
        segs[0].pos = segs[0].end; // the first connection is done
        let i = steal(&mut segs).unwrap();
        let new = segs[i];
        assert_eq!(new.pos, new.start);
        let mut all: Vec<_> = segs.iter().map(|s| (s.start, s.end)).collect();
        all.sort();
        for w in all.windows(2) {
            assert!(w[0].1 <= w[1].0, "ranges overlap: {w:?}");
        }
        let total: u64 = segs.iter().map(|s| s.end - s.start).sum();
        assert_eq!(total, 10_000_000);
    }

    /// A real download over the network: `cargo test -- --ignored live`.
    #[test]
    #[ignore]
    fn live_segmented_download_matches_a_single_stream() {
        let url = "https://proof.ovh.net/files/10Mb.dat";
        let dir = std::env::temp_dir().join("un-dl-test");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("10Mb.dat");
        let _ = std::fs::remove_file(&path);
        let job = Job::new(Item {
            id: 1, url: url.into(), name: "10Mb.dat".into(), path: path.to_string_lossy().into_owned(),
            size: None, done: 0, speed: 0, connections: 8, state: State::Running, error: None,
            hls: false, page: false, added: 0, segments: Vec::new(), headers: Vec::new(),
        });
        let t = Instant::now();
        run_file(&job).unwrap();
        let took = t.elapsed();
        let mut single = Vec::new();
        agent().get(url).call().unwrap().body_mut().as_reader().read_to_end(&mut single).unwrap();
        let got = std::fs::read(&path).unwrap();
        assert_eq!(got.len(), single.len());
        assert!(got == single, "bytes differ");
        eprintln!("8 connections: {} MB in {:.2}s, {} ranges", got.len() / 1_000_000, took.as_secs_f64(), job.item().segments.len());
    }

    #[test]
    fn cookies_go_only_to_their_own_site_over_https() {
        assert!(cookie_allowed("https://site.org/file.zip", Some("site.org")));
        assert!(!cookie_allowed("https://cdn.other.net/seg1.ts", Some("site.org")));
        assert!(!cookie_allowed("http://site.org/file.zip", Some("site.org")), "never in clear text");
        assert!(!cookie_allowed("https://site.org/file.zip", None));
    }

    #[test]
    fn small_ranges_are_not_split() {
        let mut segs = vec![Segment { start: 0, end: 100, pos: 10 }];
        assert_eq!(steal(&mut segs), None);
    }

    #[test]
    fn names_come_from_the_server_or_the_link() {
        assert_eq!(name_from("https://x.org/a/My%20File.zip?x=1", None), "My File.zip");
        assert_eq!(name_from("https://x.org/a", Some("attachment; filename=\"r.pdf\"")), "r.pdf");
        assert_eq!(name_from("https://x.org/a", Some("attachment; filename*=UTF-8''caf%C3%A9.txt")), "café.txt");
        assert_eq!(clean_name("a<b>:c?.mp4"), "a_b__c_.mp4");
    }

    #[test]
    fn finds_media_on_a_page() {
        let html = r#"<video src="/v/clip.mp4"></video><source src='https://cdn.x/a.webm'>
            <script>{"hls":"https:\/\/cdn.x\/live\/index.m3u8?t=1","img":"/p.png"}</script>
            <a href="/song.mp3">song</a>"#;
        let found = media_in("https://site.org/page/", html);
        let urls: Vec<_> = found.iter().map(|f| (f.kind, f.url.as_str())).collect();
        assert_eq!(urls[0], ("stream", "https://cdn.x/live/index.m3u8?t=1"));
        assert!(urls.contains(&("video", "https://site.org/v/clip.mp4")));
        assert!(urls.contains(&("video", "https://cdn.x/a.webm")));
        assert!(urls.contains(&("audio", "https://site.org/song.mp3")));
        assert_eq!(found.len(), 4);
    }

    #[test]
    fn picks_the_best_stream_variant() {
        let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=800000\nlow.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=5000000,RESOLUTION=1920x1080\nhd/index.m3u8\n";
        assert_eq!(best_variant("https://c.x/v/master.m3u8", master).as_deref(), Some("https://c.x/v/hd/index.m3u8"));
        let media = "#EXTM3U\n#EXTINF:4,\nseg0.ts\n#EXTINF:4,\nhttps://o.x/seg1.ts\n";
        assert_eq!(playlist_uris("https://c.x/v/hd/index.m3u8", media), ["https://c.x/v/hd/seg0.ts", "https://o.x/seg1.ts"]);
    }
}
