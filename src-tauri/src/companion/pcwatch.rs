//! A live look at the PC for the Tools tab and the pet: internet speed,
//! downloads in progress, video exports, graphics load and how steady the
//! connection is. One light thread: a look a second while the Tools tab is
//! open, every five seconds otherwise, nothing while the companion is off.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter};

use super::health::Health;
use super::{HEALTH_EVENT, now_ms};
use crate::{platform, settings};

pub const DOWNLOAD_EVENT: &str = "companion://download";
pub const EXPORT_EVENT: &str = "companion://export";
pub const SLOW_EVENT: &str = "companion://slow";

/// The Tools tab asked this recently: look every second.
const LIVE_FOR_MS: u64 = 5_000;
const FAST: Duration = Duration::from_secs(1);
const SLOW: Duration = Duration::from_secs(5);
/// The connection is tried this often.
const PING_EVERY_MS: u64 = 60_000;
const PING_BAD_MS: u32 = 700;
const PING_WINDOW: usize = 5;
const PING_BAD_COUNT: usize = 3;
const SLOW_QUIET_MS: u64 = 30 * 60_000;

/// An export writes at least this fast…
const EXPORT_BUSY_BPS: u64 = 1_500_000;
/// …for this long before it counts as one.
const EXPORT_START_MS: u64 = 20_000;
/// Writing below this…
const EXPORT_CALM_BPS: u64 = 300_000;
/// …for this long: it is done.
const EXPORT_DONE_MS: u64 = 15_000;

/// The video apps whose exports are watched, by program name.
const EXPORTERS: [(&str, &str); 4] = [
    ("adobe premiere pro.exe", "Premiere Pro"),
    ("afterfx.exe", "After Effects"),
    ("aerender.exe", "After Effects"),
    ("adobe media encoder.exe", "Media Encoder"),
];
/// What browsers name a download in progress.
const PARTIAL_EXTS: [&str; 4] = ["crdownload", "part", "partial", "download"];

static LIVE_ASKED: AtomicU64 = AtomicU64::new(0);
static LIVE: Mutex<Option<Live>> = Mutex::new(None);

/// Mirrors `PcLive` in `src/ipc/pc.ts`.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Live {
    /// Bytes a second.
    pub down_bps: u64,
    pub up_bps: u64,
    /// Graphics load in percent, when Windows reports it.
    pub gpu: Option<u32>,
    /// The last connection check in milliseconds; None when it failed or never ran.
    pub ping_ms: Option<u32>,
    pub downloads: Vec<Download>,
    pub exports: Vec<Export>,
    /// The camera or the microphone in use by some app.
    pub camera: bool,
    pub mic: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Download {
    pub name: String,
    pub bytes: u64,
    pub bps: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Export {
    pub app: String,
    pub minutes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadDone {
    pub name: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SlowConnection {
    /// The typical answer time; None when nothing answered.
    pub ping_ms: Option<u32>,
    /// Tries without an answer, out of the last five.
    pub lost: u32,
}

// ---------- downloads ----------

/// How long a partial file may sit unchanged before it is treated as paused or
/// abandoned rather than an active download.
const DOWNLOAD_IDLE_MS: u64 = 10_000;

struct Partial {
    bytes: u64,
    at: u64,
    bps: u64,
    /// When the file last grew (`None` if it has never grown since first seen).
    last_grew: Option<u64>,
}

#[derive(Default)]
struct Downloads {
    seen: HashMap<PathBuf, Partial>,
}

fn final_path(partial: &Path) -> PathBuf {
    partial.with_extension("")
}

fn display_name(partial: &Path) -> String {
    final_path(partial)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

impl Downloads {
    /// `found`: the partial files now and their sizes. `finished`: the size of
    /// a finished file, if it is there. Returns those in progress and those done.
    fn update(
        &mut self,
        now: u64,
        found: Vec<(PathBuf, u64)>,
        finished: impl Fn(&Path) -> Option<u64>,
    ) -> (Vec<Download>, Vec<DownloadDone>) {
        let mut next = HashMap::new();
        let mut live = Vec::new();
        for (path, bytes) in found {
            let (bps, last_grew) = match self.seen.remove(&path) {
                Some(p) if now > p.at => {
                    let grew = bytes > p.bytes;
                    let fresh = bytes.saturating_sub(p.bytes) * 1000 / (now - p.at);
                    // Smoothed, so the number does not jump about.
                    let bps = if p.bps == 0 {
                        fresh
                    } else {
                        (p.bps + fresh) / 2
                    };
                    (bps, if grew { Some(now) } else { p.last_grew })
                }
                Some(p) => (p.bps, p.last_grew),
                None => (0, None),
            };
            // Only report files that are actually growing (not paused/leftover `.part` files).
            if last_grew.is_some_and(|grew| now.saturating_sub(grew) < DOWNLOAD_IDLE_MS) {
                live.push(Download {
                    name: display_name(&path),
                    bytes,
                    bps,
                });
            }
            next.insert(
                path,
                Partial {
                    bytes,
                    at: now,
                    bps,
                    last_grew,
                },
            );
        }
        let done = self
            .seen
            .drain()
            .filter_map(|(path, _)| {
                let bytes = finished(&final_path(&path))?;
                Some(DownloadDone {
                    name: display_name(&path),
                    bytes,
                })
            })
            .collect();
        self.seen = next;
        live.sort_by(|a, b| a.name.cmp(&b.name));
        (live, done)
    }
}

// ---------- exports ----------

struct Writer {
    app: &'static str,
    writes: u64,
    at: u64,
    busy_since: Option<u64>,
    calm_since: Option<u64>,
}

#[derive(Default)]
struct Exports {
    procs: HashMap<u32, Writer>,
}

impl Exports {
    /// `procs`: (process id, app, bytes written so far). Returns the exports
    /// running and those that just ended.
    fn update(
        &mut self,
        now: u64,
        procs: Vec<(u32, &'static str, u64)>,
    ) -> (Vec<Export>, Vec<Export>) {
        let mut running = Vec::new();
        let mut done = Vec::new();
        let mut next = HashMap::new();
        for (pid, app, writes) in procs {
            let mut w = self.procs.remove(&pid).unwrap_or(Writer {
                app,
                writes,
                at: now,
                busy_since: None,
                calm_since: None,
            });
            if now > w.at {
                let bps = writes.saturating_sub(w.writes) * 1000 / (now - w.at);
                let started = w
                    .busy_since
                    .is_some_and(|s| now.saturating_sub(s) >= EXPORT_START_MS);
                if bps >= EXPORT_BUSY_BPS {
                    w.busy_since.get_or_insert(now);
                    w.calm_since = None;
                } else if bps < EXPORT_CALM_BPS {
                    let calm = *w.calm_since.get_or_insert(now);
                    if !started {
                        w.busy_since = None;
                    } else if now.saturating_sub(calm) >= EXPORT_DONE_MS {
                        let since = w.busy_since.take().unwrap_or(calm);
                        done.push(Export {
                            app: app.into(),
                            minutes: (calm.saturating_sub(since) / 60_000).max(1),
                        });
                        w.calm_since = None;
                    }
                }
            }
            w.writes = writes;
            w.at = now;
            if let Some(since) = w
                .busy_since
                .filter(|&s| now.saturating_sub(s) >= EXPORT_START_MS)
            {
                running.push(Export {
                    app: w.app.into(),
                    minutes: now.saturating_sub(since) / 60_000,
                });
            }
            next.insert(pid, w);
        }
        self.procs = next;
        (running, done)
    }
}

// ---------- connection ----------

#[derive(Default)]
struct Steadiness {
    tries: Vec<Option<u32>>,
    said: u64,
}

impl Steadiness {
    fn add(&mut self, now: u64, ms: Option<u32>) -> Option<SlowConnection> {
        self.tries.push(ms);
        if self.tries.len() > PING_WINDOW {
            self.tries.remove(0);
        }
        let bad = self
            .tries
            .iter()
            .filter(|t| t.is_none_or(|ms| ms > PING_BAD_MS))
            .count();
        if bad < PING_BAD_COUNT || (self.said != 0 && now.saturating_sub(self.said) < SLOW_QUIET_MS)
        {
            return None;
        }
        self.said = now;
        let mut answered: Vec<u32> = self.tries.iter().flatten().copied().collect();
        answered.sort_unstable();
        let lost = self.tries.iter().filter(|t| t.is_none()).count() as u32;
        self.tries.clear();
        Some(SlowConnection {
            ping_ms: answered.get(answered.len() / 2).copied(),
            lost,
        })
    }
}

fn ping() -> Option<u32> {
    let start = Instant::now();
    let addr = "1.1.1.1:443".parse().ok()?;
    std::net::TcpStream::connect_timeout(&addr, Duration::from_secs(2)).ok()?;
    Some(start.elapsed().as_millis() as u32)
}

// ---------- the thread ----------

/// The latest look; `watch` (the Tools tab open) makes it look every second.
#[tauri::command]
pub fn companion_pc_live(watch: Option<bool>) -> Live {
    if watch == Some(true) {
        LIVE_ASKED.store(now_ms(), Ordering::Relaxed);
    }
    LIVE.lock().ok().and_then(|l| l.clone()).unwrap_or_default()
}

pub type GpuReader = os::Gpu;

/// A fresh GPU load reader (Windows' "GPU Engine" counters), for the game strip.
pub fn gpu_reader() -> Option<os::Gpu> {
    os::Gpu::new()
}

pub fn start(app: &AppHandle) {
    let app = app.clone();
    let _ = std::thread::Builder::new()
        .name("pcwatch".into())
        .spawn(move || {
            platform::lower_thread_priority();
            let mut gpu = os::Gpu::new();
            let mut net: Option<(u64, u64, u64)> = None;
            let mut downloads = Downloads::default();
            let mut exports = Exports::default();
            let mut steady = Steadiness::default();
            let mut health = Health::default();
            let mut ping_at = 0u64;
            let mut last_ping = None;
            let dir = os::downloads_dir();
            loop {
                let c = settings::get().companion;
                if !c.enabled {
                    net = None;
                    std::thread::sleep(SLOW);
                    continue;
                }
                let now = now_ms();
                let live_on = now.saturating_sub(LIVE_ASKED.load(Ordering::Relaxed)) < LIVE_FOR_MS;
                let mut look = Live::default();

                if let Some((down, up)) = os::net_bytes() {
                    if let Some((d0, u0, t0)) = net
                        && now > t0
                    {
                        look.down_bps = down.saturating_sub(d0) * 1000 / (now - t0);
                        look.up_bps = up.saturating_sub(u0) * 1000 / (now - t0);
                    }
                    net = Some((down, up, now));
                }

                look.gpu = gpu.as_mut().and_then(|g| g.read());
                if c.health
                    && let Some(pct) = look.gpu
                    && let Some(alert) = health.gpu(now, pct, c.gpu_high)
                {
                    let _ = app.emit(HEALTH_EVENT, alert);
                }

                let found = dir.as_deref().map(os::partials).unwrap_or_default();
                let (mut live, done) = downloads.update(now, found, |p| {
                    std::fs::metadata(p)
                        .ok()
                        .filter(|m| m.is_file())
                        .map(|m| m.len())
                });
                // Include Ultimate Notch's own actively running downloads (never pending/paused).
                for item in crate::downloads::downloads_list() {
                    if item.state == crate::downloads::State::Running
                        && !live.iter().any(|d| d.name == item.name)
                    {
                        live.push(Download {
                            name: item.name,
                            bytes: item.done,
                            bps: item.speed,
                        });
                    }
                }
                look.downloads = live;
                for d in done {
                    let _ = app.emit(DOWNLOAD_EVENT, d);
                }

                let (running, ended) = exports.update(now, os::writers());
                look.exports = running;
                for e in ended {
                    let _ = app.emit(EXPORT_EVENT, e);
                }

                if now.saturating_sub(ping_at) >= PING_EVERY_MS {
                    ping_at = now;
                    if platform::internet_online() {
                        last_ping = ping();
                        if c.network
                            && let Some(slow) = steady.add(now, last_ping)
                        {
                            let _ = app.emit(SLOW_EVENT, slow);
                        }
                    }
                }
                look.ping_ms = last_ping;
                (look.camera, look.mic) = platform::capture_kinds();

                if let Ok(mut l) = LIVE.lock() {
                    *l = Some(look);
                }
                std::thread::sleep(if live_on { FAST } else { SLOW });
            }
        });
}

// ---------- speed test ----------

/// Mirrors `SpeedTest` in `src/ipc/pc.ts`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeedTest {
    pub down_mbps: f64,
    pub up_mbps: f64,
    pub ping_ms: u32,
}

const TEST_URL: &str = "https://speed.cloudflare.com";
const TEST_DOWN_BYTES: u64 = 50_000_000;
const TEST_UP_BYTES: usize = 10_000_000;
const TEST_MAX: Duration = Duration::from_secs(8);

fn mbps(bytes: u64, took: Duration) -> f64 {
    let secs = took.as_secs_f64().max(0.001);
    (bytes as f64 * 8.0 / secs / 1e6 * 10.0).round() / 10.0
}

fn speed_test() -> Result<SpeedTest, String> {
    use std::io::Read;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .into();
    let err = |e: ureq::Error| format!("speed test failed: {e}");

    // Answer time: the best of five small requests on one connection.
    let mut best = u32::MAX;
    for _ in 0..5 {
        let start = Instant::now();
        agent
            .get(format!("{TEST_URL}/__down?bytes=0"))
            .call()
            .map_err(err)?;
        best = best.min(start.elapsed().as_millis() as u32);
    }

    let start = Instant::now();
    let mut resp = agent
        .get(format!("{TEST_URL}/__down?bytes={TEST_DOWN_BYTES}"))
        .call()
        .map_err(err)?;
    let mut got = 0u64;
    {
        let mut reader = resp.body_mut().as_reader();
        let mut buf = vec![0u8; 64 * 1024];
        while start.elapsed() < TEST_MAX {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => got += n as u64,
                Err(e) => return Err(format!("speed test failed: {e}")),
            }
        }
    }
    let down = mbps(got, start.elapsed());

    let data = vec![0u8; TEST_UP_BYTES];
    let start = Instant::now();
    agent
        .post(format!("{TEST_URL}/__up"))
        .send(&data[..])
        .map_err(err)?;
    let up = mbps(TEST_UP_BYTES as u64, start.elapsed());

    Ok(SpeedTest {
        down_mbps: down,
        up_mbps: up,
        ping_ms: best,
    })
}

/// A one-click internet speed test against Cloudflare's public test server.
#[tauri::command]
pub async fn companion_speed_test() -> Result<SpeedTest, String> {
    tauri::async_runtime::spawn_blocking(speed_test)
        .await
        .map_err(|e| e.to_string())?
}

// ---------- the operating system ----------

#[cfg(windows)]
mod os {
    use std::path::{Path, PathBuf};

    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::NetworkManagement::IpHelper::{
        FreeMibTable, GetIfTable2, IF_TYPE_SOFTWARE_LOOPBACK, MIB_IF_TABLE2,
    };
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Performance::{
        PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
        PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
        PdhOpenQueryW,
    };
    use windows::Win32::System::Threading::{
        GetProcessIoCounters, IO_COUNTERS, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::core::{PCWSTR, w};

    use super::{EXPORTERS, PARTIAL_EXTS};

    /// Bytes received and sent so far by the real network adapters.
    pub fn net_bytes() -> Option<(u64, u64)> {
        let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        // SAFETY: GetIfTable2 allocates the table; it is read, then freed once.
        unsafe {
            if GetIfTable2(&mut table).is_err() || table.is_null() {
                return None;
            }
            let rows =
                std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
            let (mut down, mut up) = (0u64, 0u64);
            for r in rows {
                let flags = r.InterfaceAndOperStatusFlags._bitfield;
                // A hardware adapter, not one of the filters stacked on it.
                if flags & 1 == 1
                    && flags & 2 == 0
                    && r.Type != IF_TYPE_SOFTWARE_LOOPBACK
                    && r.OperStatus == IfOperStatusUp
                {
                    down += r.InOctets;
                    up += r.OutOctets;
                }
            }
            FreeMibTable(table as _);
            Some((down, up))
        }
    }

    /// Graphics load from Windows' own "GPU Engine" counters, as Task Manager shows it.
    pub struct Gpu {
        query: PDH_HQUERY,
        counter: PDH_HCOUNTER,
    }

    // SAFETY: PDH query handles may be used from any thread; each reader is
    // used by one thread at a time (owned, or behind a Mutex).
    unsafe impl Send for Gpu {}

    impl Gpu {
        pub fn new() -> Option<Self> {
            let mut query = PDH_HQUERY::default();
            let mut counter = PDH_HCOUNTER::default();
            // SAFETY: plain PDH calls with out-pointers to locals.
            unsafe {
                if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
                    return None;
                }
                if PdhAddEnglishCounterW(
                    query,
                    w!("\\GPU Engine(*)\\Utilization Percentage"),
                    0,
                    &mut counter,
                ) != 0
                {
                    PdhCloseQuery(query);
                    return None;
                }
                PdhCollectQueryData(query);
            }
            Some(Self { query, counter })
        }

        /// The busiest engine, summed over the apps using it.
        pub fn read(&mut self) -> Option<u32> {
            // SAFETY: the buffer is sized by PDH's first call and aligned for its items.
            unsafe {
                if PdhCollectQueryData(self.query) != 0 {
                    return None;
                }
                let (mut size, mut count) = (0u32, 0u32);
                PdhGetFormattedCounterArrayW(
                    self.counter,
                    PDH_FMT_DOUBLE,
                    &mut size,
                    &mut count,
                    None,
                );
                if size == 0 {
                    return Some(0);
                }
                let mut buf = vec![0u64; (size as usize).div_ceil(8)];
                let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
                if PdhGetFormattedCounterArrayW(
                    self.counter,
                    PDH_FMT_DOUBLE,
                    &mut size,
                    &mut count,
                    Some(items),
                ) != 0
                {
                    return None;
                }
                let mut engines: std::collections::HashMap<String, f64> =
                    std::collections::HashMap::new();
                for item in std::slice::from_raw_parts(items, count as usize) {
                    let name = item.szName.to_string().unwrap_or_default();
                    // "pid_123_luid_…_eng_0_engtype_3D": the engine is what follows the process.
                    let engine = name
                        .find("luid_")
                        .map(|i| name[i..].to_string())
                        .unwrap_or(name);
                    *engines.entry(engine).or_default() += item.FmtValue.Anonymous.doubleValue;
                }
                Some(
                    engines
                        .values()
                        .copied()
                        .fold(0.0, f64::max)
                        .clamp(0.0, 100.0)
                        .round() as u32,
                )
            }
        }
    }

    impl Drop for Gpu {
        fn drop(&mut self) {
            // SAFETY: the query was opened in `new`.
            unsafe {
                PdhCloseQuery(self.query);
            }
        }
    }

    /// The video apps running, with the bytes each has written so far.
    pub fn writers() -> Vec<(u32, &'static str, u64)> {
        let mut out = Vec::new();
        // SAFETY: a process snapshot walked once and closed; each process opened read-only and closed.
        unsafe {
            let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
                return out;
            };
            let mut entry = PROCESSENTRY32W {
                dwSize: size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
            while more {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]).to_lowercase();
                if let Some(&(_, app)) = EXPORTERS.iter().find(|(exe, _)| *exe == name)
                    && let Ok(h) = OpenProcess(
                        PROCESS_QUERY_LIMITED_INFORMATION,
                        false,
                        entry.th32ProcessID,
                    )
                {
                    let mut io = IO_COUNTERS::default();
                    if GetProcessIoCounters(h, &mut io).is_ok() {
                        out.push((entry.th32ProcessID, app, io.WriteTransferCount));
                    }
                    let _ = CloseHandle(h);
                }
                more = Process32NextW(snapshot, &mut entry).is_ok();
            }
            let _ = CloseHandle(snapshot);
        }
        out
    }

    pub fn downloads_dir() -> Option<PathBuf> {
        std::env::var_os("USERPROFILE")
            .map(|home| PathBuf::from(home).join("Downloads"))
            .filter(|p| p.is_dir())
    }

    /// Downloads in progress: the browsers' partial files, with their sizes.
    pub fn partials(dir: &Path) -> Vec<(PathBuf, u64)> {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        entries
            .flatten()
            .filter_map(|e| {
                let path = e.path();
                let ext = path.extension()?.to_string_lossy().to_lowercase();
                if !PARTIAL_EXTS.contains(&ext.as_str()) {
                    return None;
                }
                let meta = e.metadata().ok().filter(|m| m.is_file())?;
                Some((path, meta.len()))
            })
            .collect()
    }
}

#[cfg(not(windows))]
mod os {
    use std::path::{Path, PathBuf};
    pub fn net_bytes() -> Option<(u64, u64)> {
        None
    }
    pub struct Gpu;
    impl Gpu {
        pub fn new() -> Option<Self> {
            None
        }
        pub fn read(&mut self) -> Option<u32> {
            None
        }
    }
    pub fn writers() -> Vec<(u32, &'static str, u64)> {
        Vec::new()
    }
    pub fn downloads_dir() -> Option<PathBuf> {
        None
    }
    pub fn partials(_: &Path) -> Vec<(PathBuf, u64)> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: u64 = 1000;

    #[test]
    fn downloads_show_speed_and_say_when_done() {
        let mut d = Downloads::default();
        let p = PathBuf::from("C:/dl/movie.mp4.crdownload");
        let (live, _) = d.update(0, vec![(p.clone(), 1_000_000)], |_| None);
        assert!(live.is_empty(), "not shown until bytes actually grow");
        let (live, _) = d.update(S, vec![(p.clone(), 3_000_000)], |_| None);
        assert_eq!(live[0].name, "movie.mp4");
        assert_eq!(live[0].bps, 2_000_000);
        let (live, done) = d.update(2 * S, vec![], |_| Some(5_000_000));
        assert!(live.is_empty());
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].name, "movie.mp4");
        assert_eq!(done[0].bytes, 5_000_000);
    }

    #[test]
    fn stale_or_paused_partial_files_are_not_shown_as_live() {
        let mut d = Downloads::default();
        let stale = PathBuf::from("C:/dl/leftover.mxf.part");
        // Never grows: never appears in `live`.
        for t in [0, 2 * S, 10 * S, 60 * S] {
            let (live, _) = d.update(t, vec![(stale.clone(), 3_000_000_000)], |_| None);
            assert!(live.is_empty());
        }
        // Grows, then pauses: drops out once idle for DOWNLOAD_IDLE_MS.
        let paused = PathBuf::from("C:/dl/paused.zip.part");
        let (live, _) = d.update(62 * S, vec![(paused.clone(), 1_000)], |_| None);
        assert!(live.is_empty());
        let (live, _) = d.update(64 * S, vec![(paused.clone(), 500_000)], |_| None);
        assert_eq!(live.len(), 1);
        let (live, _) = d.update(64 * S + DOWNLOAD_IDLE_MS, vec![(paused, 500_000)], |_| None);
        assert!(live.is_empty());
    }

    #[test]
    fn a_cancelled_download_is_not_announced() {
        let mut d = Downloads::default();
        let p = PathBuf::from("C:/dl/a.zip.part");
        d.update(0, vec![(p, 10)], |_| None);
        let (_, done) = d.update(S, vec![], |_| None);
        assert!(done.is_empty());
    }

    #[test]
    fn an_export_starts_after_steady_writing_and_ends_when_calm() {
        let mut e = Exports::default();
        let mut written = 0u64;
        let mut ended = Vec::new();
        let mut was_running = false;
        // 3 minutes at 5 MB/s, then quiet.
        for i in 0..60u64 {
            if (1..=36).contains(&i) {
                written += 25_000_000;
            }
            let (running, done) = e.update(i * 5 * S, vec![(7, "Premiere Pro", written)]);
            was_running |= !running.is_empty();
            ended.extend(done);
        }
        assert!(was_running);
        assert_eq!(ended.len(), 1);
        assert_eq!(ended[0].app, "Premiere Pro");
        assert_eq!(ended[0].minutes, 3);
    }

    #[test]
    fn a_short_burst_is_not_an_export() {
        let mut e = Exports::default();
        let mut ended = Vec::new();
        let writes = [
            0, 10_000_000, 20_000_000, 20_000_000, 20_000_000, 20_000_000, 20_000_000,
        ];
        for (i, w) in writes.iter().enumerate() {
            let (running, done) = e.update(i as u64 * 5 * S, vec![(1, "After Effects", *w)]);
            assert!(running.is_empty());
            ended.extend(done);
        }
        assert!(ended.is_empty());
    }

    #[test]
    fn a_shaky_connection_is_said_once_then_rests() {
        let mut s = Steadiness::default();
        assert!(s.add(0, Some(30)).is_none());
        assert!(s.add(60 * S, None).is_none());
        assert!(s.add(120 * S, Some(900)).is_none());
        let slow = s.add(180 * S, None).expect("said");
        assert_eq!(slow.lost, 2);
        assert_eq!(slow.ping_ms, Some(900));
        for i in 4..9 {
            assert!(s.add(i * 60 * S, None).is_none());
        }
    }
}
