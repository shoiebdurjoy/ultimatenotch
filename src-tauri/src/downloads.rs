//! The download manager: files fetched over many connections at once, with
//! IDM's trick of dynamic segmentation. Each connection owns a byte range;
//! when one finishes, it takes over half of the largest range still left,
//! so every connection stays busy to the last byte and the end of a
//! download never crawls on a single connection. Bytes go straight to
//! their place in the file (positioned writes): no merge step afterwards.
//!
//! Progress is saved every two seconds, so pause, resume and even a restart
//! of the PC keep what was fetched. A dropped or stalled connection never
//! fails a download: each request has a short time window, and when it runs
//! out the connection asks again from the byte it reached (HTTP Range), with
//! backoff when nothing arrives. Only many attempts in a row without a byte
//! fail it, and even then ▶ carries on from where it stopped.
//!
//! New downloads wait for a confirmation (name, folder, category, size) like
//! IDM, and land in the folder the user chose (off C: by default), sorted
//! into category folders. Streams (HLS, `.m3u8`) are fetched
//! part by part, many at once, and joined in order. Pages are searched for
//! their video and audio links.

use std::fs::{File, OpenOptions};
use std::io::Read;
use std::net::Ipv4Addr;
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
/// Attempts in a row that bring no byte before a connection gives up.
const MAX_TRIES: u32 = 10;
/// The same for answers that are unlikely to change (404, 403…).
const MAX_HARD_TRIES: u32 = 3;
/// Rounds of all connections in a row without progress before failing.
const MAX_ROUNDS: u32 = 3;
/// Kept free on the disk beyond the file itself.
const SPACE_MARGIN: u64 = 64 * 1024 * 1024;
pub const CONFIRM_EVENT: &str = "downloads://confirm";
const CONFIG_FILE: &str = "downloads-config.json";
/// Who downloads say they are when the browser did not hand its own agent
/// over: an honest name. CDNs with bot protection (Hetzner, Cloudflare…)
/// hang up on a "Chrome" agent that does not talk like Chrome.
const DL_UA: &str = concat!("UltimateNotch/", env!("CARGO_PKG_VERSION"));
pub(crate) const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Waits for the user to confirm name, folder and category.
    Pending,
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
    /// IDM-style category: "Compressed", "Video", "Music", "Programs",
    /// "Documents" or "General".
    #[serde(default = "general")]
    pub category: String,
    /// Why a running download is slow right now ("the server is not
    /// answering, retrying"), cleared when bytes flow again.
    #[serde(default, skip_deserializing)]
    pub note: Option<String>,
    #[serde(default)]
    segments: Vec<Segment>,
    /// Sent with every request: the browser's cookies, referrer and agent,
    /// so downloads behind a login work (from the browser extension). Kept
    /// on disk (in the app's own folder) so a resume after a restart still
    /// gets in; cookies only ever go back to their own site over HTTPS.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    headers: Vec<(String, String)>,
}

fn general() -> String {
    "General".into()
}

/// The category a file belongs in, from its extension.
pub fn categorize(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "zip" | "rar" | "7z" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "iso" | "cab" => "Compressed",
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "m4v" | "wmv" | "flv" | "ts" | "mpg" | "mpeg" => "Video",
        "mp3" | "m4a" | "aac" | "ogg" | "opus" | "wav" | "flac" | "wma" => "Music",
        "exe" | "msi" | "apk" | "msix" | "appx" => "Programs",
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "epub" | "csv" => "Documents",
        _ => "General",
    }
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
    /// A worker thread is alive for this job. A new one starts only after
    /// the old one has fully exited: two workers on one file corrupt it.
    running: AtomicBool,
}

impl Job {
    fn new(item: Item) -> Arc<Self> {
        Arc::new(Self { item: Mutex::new(item), stop: AtomicBool::new(false), fetched: AtomicU64::new(0), running: AtomicBool::new(false) })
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

mod links {
    use std::io::{self, Read, Write};
    use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpStream};
    use std::time::Duration;

    use socket2::{Domain, Protocol, SockAddr, Socket, Type};
    use ureq::unversioned::transport::{
        Buffers, ConnectionDetails, Connector, Either, LazyBuffers, NextTimeout, Transport,
    };

    /// A TCP connector that binds each outgoing socket to a specific local IPv4
    /// address (one adapter, e.g. Ethernet or Wi-Fi), letting one download spread
    /// its connections across every connected network link.
    #[derive(Debug)]
    pub struct Bound(pub Ipv4Addr);

    pub struct BoundTransport {
        stream: TcpStream,
        buffers: LazyBuffers,
        timeout_read: Option<Duration>,
        timeout_write: Option<Duration>,
    }

    impl std::fmt::Debug for BoundTransport {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("BoundTransport")
                .field("local", &self.stream.local_addr().ok())
                .field("peer", &self.stream.peer_addr().ok())
                .finish()
        }
    }

    impl BoundTransport {
        fn new(stream: TcpStream, buffers: LazyBuffers) -> Self {
            Self { stream, buffers, timeout_read: None, timeout_write: None }
        }
    }

    fn update_timeout(
        timeout: NextTimeout,
        previous: &mut Option<Duration>,
        stream: &TcpStream,
        f: impl Fn(&TcpStream, Option<Duration>) -> io::Result<()>,
    ) -> io::Result<()> {
        let want = timeout.not_zero().map(|t| *t);
        if want != *previous {
            f(stream, want)?;
            *previous = want;
        }
        Ok(())
    }

    impl Transport for BoundTransport {
        fn buffers(&mut self) -> &mut dyn Buffers {
            &mut self.buffers
        }

        fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), ureq::Error> {
            let timeout = timeout.for_write();
            if timeout.after.is_zero() {
                return Err(ureq::Error::Timeout(timeout.reason));
            }
            update_timeout(timeout, &mut self.timeout_write, &self.stream, TcpStream::set_write_timeout)?;
            let output = &self.buffers.output()[..amount];
            match self.stream.write_all(output) {
                Ok(()) => Ok(()),
                Err(e) if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => {
                    Err(ureq::Error::Timeout(timeout.reason))
                }
                Err(e) => Err(e.into()),
            }
        }

        fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, ureq::Error> {
            let timeout = timeout.for_read();
            if timeout.after.is_zero() {
                return Err(ureq::Error::Timeout(timeout.reason));
            }
            update_timeout(timeout, &mut self.timeout_read, &self.stream, TcpStream::set_read_timeout)?;
            let input = self.buffers.input_append_buf();
            let amount = loop {
                match self.stream.read(input) {
                    Ok(n) => break n,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => {
                        return Err(ureq::Error::Timeout(timeout.reason));
                    }
                    Err(e) => return Err(e.into()),
                }
            };
            self.buffers.input_appended(amount);
            Ok(amount > 0)
        }

        fn is_open(&mut self) -> bool {
            let Ok(()) = self.stream.set_nonblocking(true) else {
                return false;
            };
            let mut buf = [0u8; 1];
            let open = matches!(self.stream.read(&mut buf), Err(e) if e.kind() == io::ErrorKind::WouldBlock);
            let _ = self.stream.set_nonblocking(false);
            open
        }
    }

    impl<In: Transport> Connector<In> for Bound {
        type Out = Either<In, BoundTransport>;

        fn connect(&self, details: &ConnectionDetails, chained: Option<In>) -> Result<Option<Self::Out>, ureq::Error> {
            if chained.is_some() {
                return Ok(chained.map(Either::A));
            }
            let mut last_err = None;
            for addr in &details.addrs {
                let SocketAddr::V4(v4) = *addr else {
                    continue;
                };
                let sock = match Socket::new(Domain::IPV4, Type::STREAM, Some(Protocol::TCP)) {
                    Ok(s) => s,
                    Err(e) => {
                        last_err = Some(ureq::Error::Io(e));
                        continue;
                    }
                };
                if (!v4.ip().is_loopback() || self.0.is_loopback())
                    && let Err(e) = sock.bind(&SockAddr::from(SocketAddrV4::new(self.0, 0)))
                {
                    last_err = Some(ureq::Error::Io(e));
                    continue;
                }
                match sock.connect_timeout(&SockAddr::from(v4), Duration::from_secs(15)) {
                    Ok(()) => {
                        let stream: TcpStream = sock.into();
                        if details.config.no_delay() {
                            let _ = stream.set_nodelay(true);
                        }
                        let buffers = LazyBuffers::new(details.config.input_buffer_size(), details.config.output_buffer_size());
                        return Ok(Some(Either::B(BoundTransport::new(stream, buffers))));
                    }
                    Err(e) => {
                        last_err = Some(if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) {
                            ureq::Error::Timeout(ureq::Timeout::Connect)
                        } else {
                            ureq::Error::Io(e)
                        });
                    }
                }
            }
            Err(last_err.unwrap_or_else(|| {
                ureq::Error::Io(io::Error::new(io::ErrorKind::ConnectionRefused, "no IPv4 address reachable"))
            }))
        }
    }
}

fn agent_config() -> ureq::config::Config {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_recv_body(Some(Duration::from_secs(60)))
        .user_agent(DL_UA)
        .build()
}

/// Each request gets a time window rather than the whole body: 60 seconds
/// to read, after which the connection simply asks again from the byte it
/// reached. A stalled server so costs a minute, never the download.
/// When `link` is given, outgoing sockets bind to that local IPv4 adapter.
fn agent_via(link: Option<Ipv4Addr>) -> ureq::Agent {
    match link {
        Some(ip) => {
            use ureq::unversioned::resolver::DefaultResolver;
            use ureq::unversioned::transport::{Connector, RustlsConnector};
            ureq::Agent::with_parts(agent_config(), links::Bound(ip).chain(RustlsConnector::default()), DefaultResolver::default())
        }
        None => agent_config().into(),
    }
}

fn agent() -> ureq::Agent {
    agent_via(None)
}

/// Local IPv4 addresses to spread connections across when 2+ physical links
/// (e.g. Ethernet + Wi-Fi) are up and `Config.links` is enabled; `[None]`
/// otherwise (let the OS pick the default route).
fn network_links() -> Vec<Option<Ipv4Addr>> {
    if config().links {
        let addrs = crate::platform::lan_addresses();
        if addrs.len() >= 2 {
            return addrs.into_iter().map(Some).collect();
        }
    }
    vec![None]
}

/// Whether trying again could help: timeouts, dropped connections, 5xx,
/// 408 and 429 can; other 4xx answers rarely do.
fn retryable(e: &ureq::Error) -> bool {
    match e {
        ureq::Error::StatusCode(code) => !(400..500).contains(code) || matches!(code, 408 | 429),
        _ => true,
    }
}

/// How long to wait before attempt `n` (1, 2, 4… up to 30 seconds).
pub fn backoff(n: u32) -> Duration {
    Duration::from_secs(1u64 << n.saturating_sub(1).min(5)).min(Duration::from_secs(30))
}

/// Sleeps `d` unless the job is paused meanwhile; false when it was.
fn pause_for(job: &Job, d: Duration) -> bool {
    let until = Instant::now() + d;
    while Instant::now() < until {
        if job.stop.load(Ordering::Relaxed) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    !job.stop.load(Ordering::Relaxed)
}

/// `Content-Range: bytes 100-199/1000` → (100, 199, Some(1000)).
pub fn parse_content_range(v: &str) -> Option<(u64, u64, Option<u64>)> {
    let rest = v.trim().strip_prefix("bytes")?.trim_start();
    let (range, total) = rest.split_once('/')?;
    let (a, b) = range.split_once('-')?;
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?, total.trim().parse().ok()))
}

/// Whether a reply to `Range: bytes=from-…` really starts at `from`. A
/// server that ignores ranges sends the file from byte 0 with a 200, and
/// writing that at `from` would corrupt the file.
pub fn range_starts_at(status: u16, content_range: Option<&str>, from: u64) -> bool {
    status == 206 && content_range.and_then(parse_content_range).is_some_and(|(a, _, _)| a == from)
}

/// Bytes already fetched, from the ranges.
pub fn fetched(segments: &[Segment]) -> u64 {
    segments.iter().map(|s| s.pos.saturating_sub(s.start)).sum()
}

/// Saved ranges kept for a resume when they still describe a file of
/// `size` bytes (cover it exactly, positions inside their ranges); else
/// fresh ones for `n` connections.
pub fn reconcile(saved: &[Segment], size: u64, n: usize) -> Vec<Segment> {
    let mut sorted = saved.to_vec();
    sorted.sort_by_key(|s| s.start);
    let mut at = 0;
    let valid = !sorted.is_empty()
        && sorted.iter().all(|s| {
            let ok = s.start == at && s.start <= s.pos && s.pos <= s.end && s.start < s.end;
            at = s.end;
            ok
        })
        && at == size;
    if valid { saved.to_vec() } else { initial_segments(size, n) }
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

/// Where downloads go and how. Mirrors `DownloadsConfig` in `src/ipc/downloads.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    /// The main download folder.
    pub folder: String,
    /// Ask (name, folder, category) before a download starts.
    pub ask: bool,
    /// Sort files into category folders (Compressed, Video…) inside `folder`.
    pub categories: bool,
    /// Speed limit for all downloads together, bytes a second; 0 is none.
    pub limit: u64,
    /// Spread connections across every connected network link (Ethernet + Wi-Fi).
    pub links: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self { folder: default_folder().to_string_lossy().into_owned(), ask: true, categories: true, limit: 0, links: true }
    }
}

static CONFIG: LazyLock<Mutex<Option<Config>>> = LazyLock::new(Mutex::default);
/// The speed limit in force (bytes a second, 0 none), read on every chunk.
static LIMIT: AtomicU64 = AtomicU64::new(0);
/// Paces bytes to a rate: one clock shared by all connections, so the
/// limit holds for the total, at no CPU cost.
pub struct Pacer(Mutex<Option<Instant>>);

impl Pacer {
    pub const fn new() -> Self {
        Self(Mutex::new(None))
    }

    /// How long `n` bytes must wait at `bps` bytes a second.
    pub fn delay(&self, n: usize, bps: u64) -> Duration {
        if bps == 0 {
            return Duration::ZERO;
        }
        let cost = Duration::from_secs_f64(n as f64 / bps as f64);
        let mut next = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        // A slot in the past is not banked: no burst after an idle spell.
        let start = next.map_or(now, |t| t.max(now));
        *next = Some(start + cost);
        start - now
    }
}

static PACER: Pacer = Pacer::new();

fn user_downloads() -> PathBuf {
    std::env::var_os("USERPROFILE").map_or_else(std::env::temp_dir, |home| PathBuf::from(home).join("Downloads"))
}

/// `X:\Downloads` on the fixed drive other than C: with the most free
/// space, so big files stay off the system drive; the user's Downloads
/// folder when there is none.
#[cfg(windows)]
fn default_folder() -> PathBuf {
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;
    use windows::core::HSTRING;
    const DRIVE_FIXED: u32 = 3;
    (b'D'..=b'Z')
        .map(|l| PathBuf::from(format!("{}:\\", l as char)))
        .filter(|root| unsafe { GetDriveTypeW(&HSTRING::from(root.as_os_str())) } == DRIVE_FIXED)
        .filter_map(|root| free_space(&root).map(|f| (f, root)))
        .max_by_key(|(f, _)| *f)
        .map_or_else(user_downloads, |(_, root)| root.join("Downloads"))
}

#[cfg(not(windows))]
fn default_folder() -> PathBuf {
    user_downloads()
}

/// Free bytes for the user on the drive holding `dir` (or its nearest
/// existing parent).
#[cfg(windows)]
pub fn free_space(dir: &Path) -> Option<u64> {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::core::HSTRING;
    let mut p = dir;
    while !p.exists() {
        p = p.parent()?;
    }
    let mut free = 0u64;
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(p.as_os_str()), Some(&mut free), None, None).ok()? };
    Some(free)
}

#[cfg(not(windows))]
pub fn free_space(_dir: &Path) -> Option<u64> {
    None
}

fn drive_of(p: &Path) -> String {
    p.components().next().map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// Bytes still to come for other active downloads on the drive of `dir`:
/// their files are sparse, so the disk does not count them yet.
fn promised(dir: &Path, except: u64) -> u64 {
    let drive = drive_of(dir);
    jobs()
        .iter()
        .map(|j| j.item().clone())
        .filter(|i| i.id != except && matches!(i.state, State::Running | State::Queued) && drive_of(Path::new(&i.path)) == drive)
        .map(|i| i.size.unwrap_or(0).saturating_sub(i.done))
        .sum()
}

/// An error when `needed` more bytes would not fit in `dir`, beside what
/// other downloads there still need (all but `except`).
fn space_error_for(dir: &Path, needed: u64, except: u64) -> Option<String> {
    space_error(dir, needed.saturating_add(promised(dir, except)))
}

/// An error when `needed` more bytes would not fit in `dir`.
fn space_error(dir: &Path, needed: u64) -> Option<String> {
    let free = free_space(dir)?;
    (needed.saturating_add(SPACE_MARGIN) > free).then(|| {
        let drive = dir.components().next().map(|c| c.as_os_str().to_string_lossy().into_owned()).unwrap_or_default();
        format!("not enough space on {drive}: needs {}, {} free", human(needed), human(free))
    })
}

fn human(n: u64) -> String {
    let gb = n as f64 / 1_073_741_824.0;
    if gb >= 1.0 { format!("{gb:.1} GB") } else { format!("{:.0} MB", n as f64 / 1_048_576.0) }
}

fn config_path() -> Option<PathBuf> {
    APP.get()?.path().app_config_dir().ok().map(|d| d.join(CONFIG_FILE))
}

/// Waits as long as `n` bytes take under the speed limit.
fn throttle(n: usize) {
    let wait = PACER.delay(n, LIMIT.load(Ordering::Relaxed));
    if !wait.is_zero() {
        std::thread::sleep(wait);
    }
}

pub fn config() -> Config {
    let cfg = CONFIG
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(|| {
            config_path()
                .and_then(|p| std::fs::read_to_string(p).ok())
                .and_then(|t| serde_json::from_str(&t).ok())
                .unwrap_or_default()
        })
        .clone();
    LIMIT.store(cfg.limit, Ordering::Relaxed);
    // The default (largest drive) is written once, so it never moves.
    if let Some(path) = config_path()
        && !path.exists()
        && let Ok(json) = serde_json::to_string_pretty(&cfg)
    {
        let _ = path.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(path, json);
    }
    cfg
}

/// The folder a file of `category` goes to.
pub fn target_dir(cfg: &Config, category: &str) -> PathBuf {
    let base = PathBuf::from(&cfg.folder);
    if cfg.categories && category != "General" { base.join(category) } else { base }
}

fn downloads_dir() -> PathBuf {
    PathBuf::from(config().folder)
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
    free_path_where(dir, name, |p| p.exists())
}

/// `free_path`, with `taken` deciding which paths are in use.
pub fn free_path_where(dir: &Path, name: &str, taken: impl Fn(&Path) -> bool) -> PathBuf {
    let first = dir.join(name);
    if !taken(&first) {
        return first;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_owned(), format!(".{e}")),
        _ => (name.to_owned(), String::new()),
    };
    (2..10_000).map(|n| dir.join(format!("{stem} ({n}){ext}"))).find(|p| !taken(p)).unwrap_or(first)
}

/// A free path that no file, unfinished `.part` and no other download in
/// the list uses: two downloads of the same file never share a `.part`
/// (one would rename it away under the other: "cannot find the file").
fn reserve_path(dir: &Path, name: &str, except: u64) -> PathBuf {
    let others: Vec<PathBuf> = jobs()
        .iter()
        .map(|j| j.item())
        .filter(|i| i.id != except)
        .map(|i| PathBuf::from(&i.path))
        .collect();
    free_path_where(dir, name, |p| p.exists() || part_path(p).exists() || others.iter().any(|o| o == p || part_path(o) == part_path(p)))
}

/// Marks a file sparse, so writing far into a huge new file does not make
/// Windows fill everything before that point with zeros first (minutes of
/// stalled writes on a 100 GB file).
#[cfg(windows)]
fn make_sparse(file: &File) {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::IO::DeviceIoControl;
    const FSCTL_SET_SPARSE: u32 = 0x0009_00C4;
    let mut returned = 0u32;
    unsafe {
        let _ = DeviceIoControl(HANDLE(file.as_raw_handle()), FSCTL_SET_SPARSE, None, 0, None, 0, Some(&mut returned), None);
    }
}

#[cfg(not(windows))]
fn make_sparse(_file: &File) {}

fn part_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".part");
    PathBuf::from(name)
}

// ---- Positioned writes ------------------------------------------------------

#[cfg(windows)]
fn write_at(file: &File, buf: &[u8], offset: u64) -> std::io::Result<()> {
    use std::os::windows::fs::FileExt;
    let mut done = 0;
    while done < buf.len() {
        match file.seek_write(&buf[done..], offset + done as u64)? {
            0 => return Err(std::io::ErrorKind::WriteZero.into()),
            n => done += n,
        }
    }
    Ok(())
}

#[cfg(unix)]
fn write_at(file: &File, buf: &[u8], offset: u64) -> std::io::Result<()> {
    use std::os::unix::fs::FileExt;
    file.write_all_at(buf, offset)
}

// ---- The engine ------------------------------------------------------------

/// Follows redirects one hop at a time, so the cookie rule is applied to
/// each host (ureq would carry the cookie header along to a CDN).
fn resolve(url: &str, headers: &[(String, String)]) -> Result<(String, ureq::http::Response<ureq::Body>), ureq::Error> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_recv_body(Some(Duration::from_secs(60)))
        .max_redirects(0)
        .user_agent(DL_UA)
        .build()
        .into();
    let mut current = url.to_owned();
    for _ in 0..10 {
        let resp = get(&agent, &current, headers).header("Range", "bytes=0-0").call()?;
        if !resp.status().is_redirection() {
            return Ok((current, resp));
        }
        let Some(next) = resp
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .and_then(|loc| tauri::Url::parse(&current).ok()?.join(loc).ok())
        else {
            return Ok((current, resp));
        };
        current = next.to_string();
    }
    Err(ureq::Error::TooManyRedirects)
}

/// What the server says about a URL: size, ranges, name. Tried a few times.
fn probe(url: &str, headers: &[(String, String)]) -> Result<(Option<u64>, bool, String), String> {
    probe_final(url, headers).map(|(_, size, ranged, name)| (size, ranged, name))
}

/// `probe`, plus the link the redirects end at.
fn probe_final(url: &str, headers: &[(String, String)]) -> Result<(String, Option<u64>, bool, String), String> {
    let mut last = String::new();
    for attempt in 1..=MAX_HARD_TRIES {
        match resolve(url, headers) {
            Ok((final_url, resp)) => {
                let h = resp.headers();
                let disposition = h.get("content-disposition").and_then(|v| v.to_str().ok()).map(str::to_owned);
                let ranged = resp.status().as_u16() == 206;
                let size = if ranged {
                    h.get("content-range").and_then(|v| v.to_str().ok()).and_then(parse_content_range).and_then(|(_, _, t)| t)
                } else {
                    h.get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok())
                };
                return Ok((final_url, size, ranged, name_from(url, disposition.as_deref())));
            }
            Err(e) => {
                last = explain(&e);
                if !retryable(&e) && attempt >= 2 {
                    break;
                }
                std::thread::sleep(backoff(attempt));
            }
        }
    }
    Err(last)
}

/// An error in words the user can act on.
fn explain(e: &ureq::Error) -> String {
    match e {
        ureq::Error::StatusCode(404 | 410) => "the link has expired or the file was removed (404): add it again from the browser".into(),
        ureq::Error::StatusCode(401 | 403) => "the server refused (403): the link may have expired, add it again from the browser".into(),
        other => other.to_string(),
    }
}

type Attempt = (u64, Result<(), (String, bool)>);

/// One request for the rest of range `index`. Returns the bytes written
/// and how it ended (error text, and whether trying again may help).
fn fetch_range(job: &Job, agent: &ureq::Agent, file: &File, url: &str, headers: &[(String, String)], index: usize) -> Attempt {
    let (from, to) = {
        let item = job.item();
        let s = item.segments[index];
        (s.pos, s.end)
    };
    if from >= to {
        return (0, Ok(()));
    }
    let resp = match get(agent, url, headers).header("Range", &format!("bytes={from}-{}", to - 1)).call() {
        Ok(r) => r,
        Err(e) => return (0, Err((explain(&e), retryable(&e)))),
    };
    let cr = resp.headers().get("content-range").and_then(|v| v.to_str().ok()).map(str::to_owned);
    if !range_starts_at(resp.status().as_u16(), cr.as_deref(), from) {
        return (0, Err(("the server did not resume at the right byte".into(), true)));
    }
    let mut body = resp.into_body();
    let mut reader = body.as_reader();
    let mut buf = vec![0u8; CHUNK];
    let mut got = 0u64;
    loop {
        if job.stop.load(Ordering::Relaxed) {
            return (got, Ok(()));
        }
        let n = match reader.read(&mut buf) {
            Ok(0) => return (got, Ok(())),
            Ok(n) => n,
            Err(e) => return (got, Err((e.to_string(), true))),
        };
        throttle(n);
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
            if let Err(e) = write_at(file, &buf[..allowed], at) {
                // Not written: the range goes back, so a resume fetches it again.
                let mut item = job.item();
                item.segments[index].pos = at;
                item.done = item.done.saturating_sub(allowed as u64);
                return (got, Err((format!("could not write the file: {e}"), false)));
            }
            got += allowed as u64;
            job.fetched.fetch_add(allowed as u64, Ordering::Relaxed);
        }
        if allowed < n {
            return (got, Ok(()));
        }
    }
}

/// Fetches range `index` to its end, asking again from the byte reached
/// whenever a request ends early, times out or fails.
fn fill(job: &Job, agent: &ureq::Agent, file: &File, url: &str, headers: &[(String, String)], index: usize) -> Result<(), String> {
    let mut tries = 0u32;
    loop {
        if job.stop.load(Ordering::Relaxed) || job.item().segments[index].left() == 0 {
            return Ok(());
        }
        let (got, result) = fetch_range(job, agent, file, url, headers, index);
        if got > 0 {
            tries = 0;
            job.item().note = None;
            match result {
                Err((e, false)) => return Err(e),
                // Ended early with little gained: a breath before asking again.
                Err(_) if got < 1024 * 1024 && !pause_for(job, Duration::from_secs(1)) => return Ok(()),
                _ => {}
            }
            continue;
        }
        let (error, soft) = result.err().unwrap_or_else(|| ("the server sent nothing".to_owned(), true));
        tries += 1;
        if tries >= if soft { MAX_TRIES } else { MAX_HARD_TRIES } {
            return Err(error);
        }
        job.item().note = Some(format!("server not answering, retrying… ({error})"));
        if !pause_for(job, backoff(tries)) {
            return Ok(());
        }
    }
}

/// The next range for a free connection: one nobody works on, else half
/// of the largest one left.
fn next_segment(job: &Job, claimed: &Mutex<Vec<usize>>) -> Option<usize> {
    let mut item = job.item();
    let mut claimed = claimed.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(i) = (0..item.segments.len()).find(|i| item.segments[*i].left() > 0 && !claimed.contains(i)) {
        claimed.push(i);
        return Some(i);
    }
    let i = steal(&mut item.segments)?;
    claimed.push(i);
    Some(i)
}

/// One connection: fills ranges until nothing is worth taking.
fn connection(job: &Job, file: &File, url: &str, claimed: &Mutex<Vec<usize>>, link: Option<Ipv4Addr>) -> Result<(), String> {
    let agent = agent_via(link);
    let headers = job.item().headers.clone();
    while let Some(index) = next_segment(job, claimed) {
        if let Err(e) = fill(job, &agent, file, url, &headers, index) {
            // Handed back, for another connection or the next round.
            claimed.lock().unwrap_or_else(|e| e.into_inner()).retain(|&i| i != index);
            return Err(e);
        }
        if job.stop.load(Ordering::Relaxed) {
            return Ok(());
        }
    }
    Ok(())
}

/// Many connections over ranges, in rounds: a round that leaves bytes
/// behind (every connection gave up) is followed by another while rounds
/// still make progress.
fn run_ranged(job: &Arc<Job>, file: &File, url: &str, size: u64) -> Result<(), String> {
    let connections = {
        let mut item = job.item();
        let n = item.connections.max(1) as usize;
        item.segments = reconcile(&item.segments, size, n);
        item.done = fetched(&item.segments);
        n
    };
    let links = network_links();
    let mut idle_rounds = 0;
    loop {
        let before = job.item().done;
        let claimed = Mutex::new(Vec::new());
        let errors: Vec<String> = std::thread::scope(|scope| {
            let claimed = &claimed;
            let handles: Vec<_> = (0..connections)
                .map(|i| {
                    let link = links[i % links.len()];
                    scope.spawn(move || connection(job, file, url, claimed, link))
                })
                .collect();
            handles.into_iter().filter_map(|h| h.join().ok().and_then(Result::err)).collect()
        });
        if job.stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        let (left, done) = {
            let item = job.item();
            (item.segments.iter().map(Segment::left).sum::<u64>(), item.done)
        };
        if left == 0 {
            return Ok(());
        }
        idle_rounds = if done > before { 0 } else { idle_rounds + 1 };
        if idle_rounds >= MAX_ROUNDS {
            return Err(errors.into_iter().next().unwrap_or_else(|| "the server stopped sending".into()));
        }
        if !pause_for(job, Duration::from_secs(5)) {
            return Ok(());
        }
    }
}

/// No ranges: one connection from the start, started over on failure.
fn run_single(job: &Arc<Job>, file: &File, url: &str, size: Option<u64>) -> Result<(), String> {
    let headers = job.item().headers.clone();
    let agent = agent();
    let mut tries = 0;
    loop {
        {
            let mut item = job.item();
            item.size = size;
            item.done = 0;
            item.connections = 1;
            item.segments.clear();
        }
        let mut at = 0u64;
        let mut attempt = || -> Result<(), (String, bool)> {
            let resp = get(&agent, url, &headers).call().map_err(|e| (explain(&e), retryable(&e)))?;
            let mut body = resp.into_body();
            let mut reader = body.as_reader();
            let mut buf = vec![0u8; CHUNK];
            loop {
                if job.stop.load(Ordering::Relaxed) {
                    return Ok(());
                }
                let n = reader.read(&mut buf).map_err(|e| (e.to_string(), true))?;
                if n == 0 {
                    return Ok(());
                }
                throttle(n);
                write_at(file, &buf[..n], at).map_err(|e| (format!("could not write the file: {e}"), false))?;
                at += n as u64;
                job.fetched.fetch_add(n as u64, Ordering::Relaxed);
                job.item().done = at;
            }
        };
        let result = attempt();
        tries += 1;
        let (error, soft) = match result {
            Ok(()) if job.stop.load(Ordering::Relaxed) => return Ok(()),
            Ok(()) if size.is_none_or(|s| s == at) => {
                let _ = file.set_len(at);
                return Ok(());
            }
            Ok(()) => ("the server keeps closing the connection early".to_owned(), true),
            Err(e) => e,
        };
        if tries >= if soft { MAX_TRIES } else { MAX_HARD_TRIES } {
            return Err(error);
        }
        if !pause_for(job, backoff(tries)) {
            return Ok(());
        }
    }
}

/// Moves the finished `.part` to its name, never over a file that appeared
/// there meanwhile.
fn finish(job: &Job, part: &Path, path: &Path) -> Result<(), String> {
    let target = if path.exists() {
        let dir = path.parent().unwrap_or(Path::new("."));
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        free_path(dir, &name)
    } else {
        path.to_path_buf()
    };
    std::fs::rename(part, &target).map_err(|e| format!("could not finish the file: {e}"))?;
    if target != path {
        let mut item = job.item();
        item.path = target.to_string_lossy().into_owned();
        item.name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    }
    Ok(())
}

fn run_file(job: &Arc<Job>) -> Result<(), String> {
    let (url, path, headers) = {
        let item = job.item();
        (item.url.clone(), PathBuf::from(&item.path), item.headers.clone())
    };
    let part = part_path(&path);
    let had = {
        let item = job.item();
        (!item.segments.is_empty()).then_some(item.size).flatten()
    };
    let mut probed = probe_final(&url, &headers)?;
    // A saved, ranged download whose server answers oddly once (no range,
    // no size) is asked again rather than started over from byte 0.
    for attempt in 1..=MAX_HARD_TRIES {
        if had.is_none() || (probed.2 && probed.1.is_some()) {
            break;
        }
        if !pause_for(job, backoff(attempt)) {
            return Ok(());
        }
        probed = probe_final(&url, &headers)?;
    }
    let (final_url, size, ranged, _) = probed;
    if had.is_some() && (!ranged || size.is_none()) {
        return Err("the server stopped accepting resumes for now: press ▶ to try again".into());
    }
    if had.is_some() && size != had {
        return Err("the file on the server changed size: add it again to start over".into());
    }
    let url = final_url;
    let dir = path.parent().map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    std::fs::create_dir_all(&dir).map_err(|e| format!("could not make the folder: {e}"))?;
    // A missing or wrong-sized part means the saved ranges no longer hold.
    let part_len = std::fs::metadata(&part).map(|m| m.len()).ok();
    let resuming = ranged && size.is_some() && part_len == size;
    if !resuming {
        job.item().segments.clear();
    }
    if let Some(size) = size {
        let have = if resuming { fetched(&job.item().segments) } else { 0 };
        let id = job.item().id;
        if let Some(e) = space_error_for(&dir, size.saturating_sub(have), id) {
            return Err(e);
        }
    }
    let file = OpenOptions::new().create(true).write(true).truncate(false).open(&part).map_err(|e| e.to_string())?;
    match (size, ranged) {
        (Some(size), true) => {
            job.item().size = Some(size);
            if !resuming {
                make_sparse(&file);
                file.set_len(size).map_err(|e| format!("could not make room for the file: {e}"))?;
            }
            run_ranged(job, &file, &url, size)?;
        }
        _ => run_single(job, &file, &url, size)?,
    }
    if job.stop.load(Ordering::Relaxed) {
        return Ok(());
    }
    drop(file);
    finish(job, &part, &path)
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
                    // A part is small: on a failure it is fetched again whole.
                    let mut data = Vec::new();
                    let mut got = Err(String::new());
                    for attempt in 1..=MAX_TRIES / 2 {
                        data.clear();
                        got = get(&agent, &parts[i], &headers)
                            .call()
                            .map_err(|e| explain(&e))
                            .and_then(|mut r| r.body_mut().as_reader().read_to_end(&mut data).map_err(|e| e.to_string()));
                        if got.is_ok() || !pause_for(job, backoff(attempt)) {
                            break;
                        }
                    }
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
                    if let Err(e) = out.write_all(&data) {
                        *failure.lock().unwrap_or_else(|e| e.into_inner()) = Some(format!("could not write the file: {e}"));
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

/// What the island sees: no cookies, no range list.
fn public() -> Vec<Item> {
    let mut list = snapshot();
    for item in &mut list {
        item.headers.clear();
        item.segments.clear();
    }
    list
}

/// What goes to disk: each range's position stepped back by one chunk,
/// because the last chunk claimed may still be on its way to the file.
/// A resume so fetches at most 64 KB twice, never leaves a hole.
pub fn durable(segments: &[Segment]) -> Vec<Segment> {
    segments.iter().map(|s| Segment { pos: s.pos.saturating_sub(CHUNK as u64).max(s.start), ..*s }).collect()
}

fn publish() {
    if let Some(app) = APP.get() {
        let _ = app.emit(CHANGED_EVENT, public());
    }
}

fn save() {
    use std::io::Write;
    static SAVING: Mutex<()> = Mutex::new(());
    let Some(app) = APP.get() else { return };
    let Ok(dir) = app.path().app_config_dir() else { return };
    let _one_at_a_time = SAVING.lock().unwrap_or_else(|e| e.into_inner());
    let _ = std::fs::create_dir_all(&dir);
    let mut list = snapshot();
    for item in &mut list {
        item.segments = durable(&item.segments);
    }
    let Ok(json) = serde_json::to_string(&list) else { return };
    let tmp = dir.join("downloads.json.tmp");
    let written = File::create(&tmp).and_then(|mut f| {
        f.write_all(json.as_bytes())?;
        f.sync_all()
    });
    if written.is_ok() {
        let _ = std::fs::rename(tmp, dir.join(FILE));
    }
}

fn set_state(job: &Job, state: State, error: Option<String>) {
    let mut item = job.item();
    item.state = state;
    item.error = error;
    item.speed = 0;
    item.note = None;
}

/// Starts queued downloads while fewer than `MAX_ACTIVE` run.
fn schedule() {
    static SCHEDULING: Mutex<()> = Mutex::new(());
    let _one_at_a_time = SCHEDULING.lock().unwrap_or_else(|e| e.into_inner());
    let list = jobs().clone();
    let mut slots = MAX_ACTIVE.saturating_sub(list.iter().filter(|j| j.running.load(Ordering::Acquire)).count());
    for job in list {
        if slots == 0 {
            break;
        }
        // A job resumed while its old worker is still finishing waits: that
        // worker calls `schedule` again as it exits.
        if job.item().state != State::Queued || job.running.swap(true, Ordering::AcqRel) {
            continue;
        }
        slots -= 1;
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
                Ok(()) if job.item().state != State::Running => {}
                Ok(()) => {
                    set_state(&job, State::Done, None);
                    let name = job.item().name.clone();
                    if let Some(app) = APP.get() {
                        crate::peeks::announce(app, crate::peeks::SystemPeek::DownloadDone { name });
                    }
                }
                Err(_) if stopped => {
                    if job.item().state == State::Running {
                        set_state(&job, State::Paused, None);
                    }
                }
                Err(e) => {
                    if job.item().state == State::Running {
                        set_state(&job, State::Failed, Some(e));
                    }
                }
            }
            job.running.store(false, Ordering::Release);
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
    let _ = config(); // loads the speed limit
    if let Ok(dir) = app.path().app_config_dir()
        && let Ok(text) = std::fs::read_to_string(dir.join(FILE))
        && let Some(items) = serde_json::from_str::<Vec<Item>>(&text)
            .inspect_err(|e| {
                // Kept aside, never overwritten by an empty list.
                log::warn!("downloads: could not read the list ({e}); kept as downloads.json.bad");
                let _ = std::fs::copy(dir.join(FILE), dir.join("downloads.json.bad"));
            })
            .ok()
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

/// A unique id (the time, nudged past the last one given).
fn new_id() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = now_ms();
    let prev = LAST.fetch_max(now, Ordering::Relaxed);
    if prev >= now { LAST.fetch_add(1, Ordering::Relaxed) + 1 } else { now }
}

/// Adds a download with the browser's headers (the extension's bridge).
/// With "ask first" on (the default) it waits for a confirmation in the
/// island: name, folder, category and size, like IDM.
pub fn add(url: String, connections: Option<u8>, name: Option<String>, headers: Vec<(String, String)>) -> Result<u64, String> {
    let url = url.trim().to_owned();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("only http(s) links".into());
    }
    let hls = url.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase().ends_with(".m3u8");
    let probed = if hls { None } else { probe(&url, &headers).ok() };
    let chosen = match name.filter(|n| !n.trim().is_empty()) {
        Some(n) => clean_name(&n),
        None if hls => format!("{}.ts", name_from(&url, None).trim_end_matches(".m3u8")),
        None => probed.as_ref().map_or_else(|| name_from(&url, None), |(_, _, n)| n.clone()),
    };
    // IDM's "refresh download address", automatic: the same file (name and
    // size) already partly fetched, its old link expired or failing, takes
    // the new link and carries on from where it stopped.
    let size = probed.as_ref().and_then(|(s, _, _)| *s);
    if let Some(job) = size.and_then(|size| {
        jobs()
            .iter()
            .find(|j| {
                let i = j.item();
                i.state == State::Failed
                    && i.error.as_deref().is_some_and(|e| e.contains("404") || e.contains("403") || e.contains("expired"))
                    && !i.hls
                    && !i.page
                    && i.size == Some(size)
                    && i.name == chosen
            })
            .cloned()
    }) {
        let id = {
            let mut item = job.item();
            item.url = url;
            item.headers = headers;
            item.state = State::Queued;
            item.error = None;
            item.id
        };
        save();
        schedule();
        return Ok(id);
    }
    let cfg = config();
    let category = categorize(&chosen).to_owned();
    let id = new_id();
    let path = reserve_path(&target_dir(&cfg, &category), &chosen, id);
    let item = Item {
        id,
        url,
        name: path.file_name().map_or(chosen.clone(), |n| n.to_string_lossy().into_owned()),
        path: path.to_string_lossy().into_owned(),
        size: probed.and_then(|(s, _, _)| s),
        done: 0,
        speed: 0,
        connections: connections.unwrap_or(DEFAULT_CONNECTIONS as u8).clamp(1, MAX_CONNECTIONS as u8),
        state: if cfg.ask { State::Pending } else { State::Queued },
        error: None,
        hls,
        page: false,
        added: now_ms(),
        category,
        note: None,
        segments: Vec::new(),
        headers,
    };
    jobs().insert(0, Job::new(item));
    if cfg.ask {
        if let Some(app) = APP.get() {
            let _ = app.emit(CONFIRM_EVENT, id);
        }
        publish();
    } else {
        schedule();
    }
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
    let id = new_id();
    let path = reserve_path(&target_dir(&config(), "Video"), &format!("{host} video"), id);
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
        category: "Video".into(),
        note: None,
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

/// Starts (or keeps for later, `start` false) a download waiting for its
/// confirmation, with the name and folder the user chose.
#[tauri::command]
pub async fn downloads_confirm(id: u64, name: String, folder: String, category: Option<String>, start: bool) -> Result<(), String> {
    let job = find(id).ok_or("this download is gone")?;
    let folder = PathBuf::from(folder.trim());
    if !folder.is_absolute() {
        return Err("choose a full folder, like D:\\Downloads".into());
    }
    std::fs::create_dir_all(&folder).map_err(|e| format!("could not make the folder: {e}"))?;
    let size = job.item().size;
    if let Some(e) = size.and_then(|s| space_error_for(&folder, s, id)) {
        return Err(e);
    }
    let path = reserve_path(&folder, &clean_name(&name), id);
    {
        let mut item = job.item();
        if item.state != State::Pending {
            return Ok(());
        }
        item.path = path.to_string_lossy().into_owned();
        item.name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if let Some(c) = category.filter(|c| !c.is_empty()) {
            item.category = c;
        }
        item.state = if start { State::Queued } else { State::Paused };
    }
    save();
    schedule();
    Ok(())
}

#[tauri::command]
pub fn downloads_config() -> Config {
    config()
}

#[tauri::command]
pub async fn downloads_set_config(config: Config) -> Result<(), String> {
    let folder = PathBuf::from(config.folder.trim());
    if !folder.is_absolute() {
        return Err("choose a full folder, like D:\\Downloads".into());
    }
    std::fs::create_dir_all(&folder).map_err(|e| format!("could not make the folder: {e}"))?;
    let path = config_path().ok_or("no settings folder")?;
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(&path, serde_json::to_string_pretty(&config).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    LIMIT.store(config.limit, Ordering::Relaxed);
    *CONFIG.lock().unwrap_or_else(|e| e.into_inner()) = Some(config);
    Ok(())
}

/// The folder a category goes to under the current settings.
#[tauri::command]
pub fn downloads_target(category: String) -> String {
    target_dir(&config(), &category).to_string_lossy().into_owned()
}

/// Free bytes on the drive of `folder`.
#[tauri::command]
pub async fn downloads_space(folder: String) -> Option<u64> {
    free_space(Path::new(folder.trim()))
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

/// Shows the file in Explorer (or opens its folder if the file was moved/deleted).
#[tauri::command]
pub fn downloads_reveal(id: u64) {
    if let Some(job) = find(id) {
        let raw = job.item().path.clone();
        let path = PathBuf::from(&raw);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let clean = raw.replace('/', "\\").replace('"', "");
            if path.exists() {
                // Keep `/select,` unquoted and quote only the path: Rust's `.arg()`
                // quotes the whole token when the path has spaces, which makes Explorer
                // fall back to opening the Documents folder.
                let _ = std::process::Command::new("explorer.exe")
                    .raw_arg(format!("/select,\"{clean}\""))
                    .spawn();
            } else {
                let dir = path
                    .parent()
                    .filter(|p| p.exists())
                    .map(Path::to_path_buf)
                    .unwrap_or_else(downloads_dir);
                let _ = std::process::Command::new("explorer.exe").arg(dir).spawn();
            }
        }
        #[cfg(not(windows))]
        {
            let _ = std::process::Command::new("explorer").arg(format!("/select,{raw}")).spawn();
        }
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
            hls: false, page: false, added: 0, category: general(), note: None, segments: Vec::new(), headers: Vec::new(),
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

    /// Probes a real link: `UN_PROBE=<url> cargo test -- --ignored probe_live`.
    #[test]
    #[ignore]
    fn probe_live() {
        let url = std::env::var("UN_PROBE").unwrap_or_else(|_| "https://fsn1-speed.hetzner.com/10GB.bin".into());
        let t = Instant::now();
        let got = probe_final(&url, &[]);
        eprintln!("{:?} in {:.1}s", got, t.elapsed().as_secs_f64());
        assert!(got.is_ok_and(|(_, size, ranged, _)| size.is_some() && ranged));
    }

    /// A big real download: `UN_BIG=<url> cargo test -- --ignored big_live`.
    #[test]
    #[ignore]
    fn big_live() {
        let url = std::env::var("UN_BIG").unwrap_or_else(|_| "https://fsn1-speed.hetzner.com/1GB.bin".into());
        let dir = std::env::temp_dir().join("un-dl-big");
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("big.bin");
        let job = test_job(&url, &path);
        let t = Instant::now();
        run_file(&job).unwrap();
        let secs = t.elapsed().as_secs_f64();
        let len = std::fs::metadata(&path).unwrap().len();
        assert_eq!(Some(len), job.item().size);
        eprintln!("{} MB in {secs:.1}s = {:.1} MB/s over {} ranges", len / 1_048_576, len as f64 / 1_048_576.0 / secs, job.item().segments.len());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Measures each connected network link (Ethernet, Wi-Fi…) alone for 12 s,
    /// then all together if 2+ are up: `cargo test --lib -- --ignored --nocapture links_live`.
    #[test]
    #[ignore]
    fn links_live() {
        let url = std::env::var("UN_LINKS").unwrap_or_else(|_| "https://fsn1-speed.hetzner.com/1GB.bin".into());
        let addrs = crate::platform::lan_addresses();
        eprintln!("Detected LAN links: {addrs:?}");
        assert!(!addrs.is_empty(), "no physical LAN links found");
        let (_, size, ranged, _) = probe_final(&url, &[]).expect("probe failed");
        let size = size.expect("server did not report size");
        assert!(ranged, "server must support Range requests");

        let measure = |label: &str, links: &[Option<Ipv4Addr>], conns: usize| -> f64 {
            let stop = AtomicBool::new(false);
            let total = AtomicU64::new(0);
            let step = size / conns.max(1) as u64;
            let started = Instant::now();
            std::thread::scope(|scope| {
                for i in 0..conns {
                    let link = links[i % links.len()];
                    let url = &url;
                    let stop = &stop;
                    let total = &total;
                    let from = i as u64 * step;
                    let to = ((i + 1) as u64 * step).saturating_sub(1);
                    scope.spawn(move || {
                        let agent = agent_via(link);
                        let Ok(resp) = agent.get(url).header("Range", &format!("bytes={from}-{to}")).call() else {
                            return;
                        };
                        let mut body = resp.into_body();
                        let mut reader = body.as_reader();
                        let mut buf = vec![0u8; CHUNK];
                        while !stop.load(Ordering::Relaxed) {
                            match reader.read(&mut buf) {
                                Ok(0) | Err(_) => break,
                                Ok(n) => {
                                    total.fetch_add(n as u64, Ordering::Relaxed);
                                }
                            }
                        }
                    });
                }
                std::thread::sleep(Duration::from_secs(12));
                stop.store(true, Ordering::Relaxed);
            });
            let secs = started.elapsed().as_secs_f64();
            let bytes = total.load(Ordering::Relaxed);
            let mbps = bytes as f64 / 1_048_576.0 / secs;
            eprintln!("{label}: {:.1} MB in {secs:.1}s = {mbps:.2} MB/s ({conns} connections)", bytes as f64 / 1_048_576.0);
            mbps
        };

        let mut sum = 0.0;
        for ip in &addrs {
            sum += measure(&format!("Link {ip}"), &[Some(*ip)], 4);
        }
        if addrs.len() >= 2 {
            let all: Vec<Option<Ipv4Addr>> = addrs.iter().copied().map(Some).collect();
            let combined = measure("All links together", &all, 8);
            eprintln!("Sum of individual links: {sum:.2} MB/s vs combined: {combined:.2} MB/s");
        }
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

    #[test]
    fn content_range_and_resume_checks() {
        assert_eq!(parse_content_range("bytes 100-199/1000"), Some((100, 199, Some(1000))));
        assert_eq!(parse_content_range("bytes 0-0/*"), Some((0, 0, None)));
        assert_eq!(parse_content_range("nonsense"), None);
        assert!(range_starts_at(206, Some("bytes 500-999/1000"), 500));
        assert!(!range_starts_at(200, None, 500), "a 200 ignores the range: never written at an offset");
        assert!(!range_starts_at(206, Some("bytes 0-999/1000"), 500), "wrong start");
    }

    #[test]
    fn saved_ranges_are_kept_only_when_they_still_fit() {
        let mut segs = initial_segments(1000, 4);
        segs[1].pos += 100;
        assert_eq!(reconcile(&segs, 1000, 4), segs, "a resume keeps its progress");
        assert_eq!(fetched(&segs), 100);
        assert_eq!(reconcile(&segs, 2000, 4), initial_segments(2000, 4), "the file changed size");
        let mut gap = segs.clone();
        gap.remove(2);
        assert_eq!(reconcile(&gap, 1000, 4), initial_segments(1000, 4), "a hole would leave bytes unfetched");
        let mut bad = segs.clone();
        bad[0].pos = bad[0].end + 1;
        assert_eq!(reconcile(&bad, 1000, 4), initial_segments(1000, 4));
        assert_eq!(reconcile(&[], 1000, 2), initial_segments(1000, 2));
    }

    #[test]
    fn the_speed_limit_paces_the_total() {
        let pacer = Pacer::new();
        // 2 MB at 4 MB/s, from several connections: half a second in all.
        let total: Duration = (0..32).map(|_| pacer.delay(64 * 1024, 4 * 1024 * 1024)).max().unwrap();
        assert!(total >= Duration::from_millis(450) && total <= Duration::from_millis(500), "{total:?}");
        assert_eq!(pacer.delay(64 * 1024, 0), Duration::ZERO, "no limit");
    }

    #[test]
    fn saved_positions_never_claim_unwritten_bytes() {
        let segs = [Segment { start: 0, end: 1_000_000, pos: 500_000 }, Segment { start: 1_000_000, end: 2_000_000, pos: 1_010_000 }];
        let d = durable(&segs);
        assert_eq!(d[0].pos, 500_000 - CHUNK as u64);
        assert_eq!(d[1].pos, 1_000_000, "never before its start");
        assert_eq!(reconcile(&d, 2_000_000, 8), d, "still a valid resume");
    }

    #[test]
    fn part_files_never_collide() {
        assert_ne!(part_path(Path::new("d/foo")), part_path(Path::new("d/foo.bin")));
        assert_eq!(part_path(Path::new("d/a.rar")), PathBuf::from("d/a.rar.part"));
    }

    #[test]
    fn backoff_grows_and_stays_bounded() {
        assert_eq!(backoff(1), Duration::from_secs(1));
        assert_eq!(backoff(3), Duration::from_secs(4));
        assert_eq!(backoff(40), Duration::from_secs(30));
    }

    #[test]
    fn categories_and_their_folders() {
        assert_eq!(categorize("Shorts Editors Package.rar"), "Compressed");
        assert_eq!(categorize("Dune.MP4"), "Video");
        assert_eq!(categorize("setup.exe"), "Programs");
        assert_eq!(categorize("noext"), "General");
        let cfg = Config { folder: "D:\\Downloads".into(), ask: true, categories: true, limit: 0, links: true };
        assert_eq!(target_dir(&cfg, "Compressed"), PathBuf::from("D:\\Downloads").join("Compressed"));
        assert_eq!(target_dir(&cfg, "General"), PathBuf::from("D:\\Downloads"));
        assert_eq!(target_dir(&Config { categories: false, ..cfg }, "Video"), PathBuf::from("D:\\Downloads"));
    }

    #[test]
    fn free_paths_skip_taken_names() {
        let taken = [PathBuf::from("d").join("a.zip"), PathBuf::from("d").join("a (2).zip")];
        let p = free_path_where(Path::new("d"), "a.zip", |p| taken.iter().any(|t| t == p));
        assert_eq!(p, PathBuf::from("d").join("a (3).zip"));
    }

    /// A local server that answers ranges and cuts every third reply off
    /// halfway, like a flaky CDN.
    fn flaky_server(data: Arc<Vec<u8>>, throttle: bool) -> String {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let count = Arc::new(AtomicU64::new(0));
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (data, count) = (data.clone(), count.clone());
                std::thread::spawn(move || {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut range = None;
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                            break;
                        }
                        if let Some(v) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                            let (a, b) = v.trim().split_once('-').unwrap();
                            range = Some((a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap()));
                        }
                    }
                    let mut out = stream;
                    let (a, b) = range.unwrap_or((0, data.len() - 1));
                    let body = &data[a..=b];
                    let head = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {a}-{b}/{}\r\nConnection: close\r\n\r\n",
                        body.len(),
                        data.len()
                    );
                    let _ = out.write_all(head.as_bytes());
                    let n = count.fetch_add(1, Ordering::Relaxed);
                    let cut = if n % 3 == 2 && body.len() > 2 { body.len() / 2 } else { body.len() };
                    for chunk in body[..cut].chunks(32 * 1024) {
                        if out.write_all(chunk).is_err() {
                            return;
                        }
                        if throttle {
                            std::thread::sleep(Duration::from_millis(3));
                        }
                    }
                });
            }
        });
        format!("http://{addr}/file.bin")
    }

    fn test_job(url: &str, path: &Path) -> Arc<Job> {
        Job::new(Item {
            id: 7, url: url.into(), name: "file.bin".into(), path: path.to_string_lossy().into_owned(),
            size: None, done: 0, speed: 0, connections: 8, state: State::Running, error: None,
            hls: false, page: false, added: 0, category: general(), note: None, segments: Vec::new(), headers: Vec::new(),
        })
    }

    fn pattern(len: usize) -> Arc<Vec<u8>> {
        Arc::new((0..len).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect())
    }

    #[test]
    fn eight_connections_survive_dropped_replies_and_merge_exactly() {
        let data = pattern(6 * 1024 * 1024 + 123);
        let url = flaky_server(data.clone(), false);
        let dir = std::env::temp_dir().join(format!("un-dl-merge-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("file.bin");
        let job = test_job(&url, &path);
        run_file(&job).expect("retries carry it through");
        let got = std::fs::read(&path).unwrap();
        assert_eq!(got.len(), data.len());
        assert!(got == *data, "segments merged with wrong bytes");
        assert_eq!(job.item().done, data.len() as u64);
        assert!(!part_path(&path).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pause_then_resume_continues_from_the_saved_ranges() {
        let data = pattern(8 * 1024 * 1024);
        let url = flaky_server(data.clone(), true);
        let dir = std::env::temp_dir().join(format!("un-dl-resume-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("file.bin");
        let job = test_job(&url, &path);
        let runner = {
            let job = job.clone();
            std::thread::spawn(move || run_file(&job))
        };
        while job.item().done < 2 * 1024 * 1024 {
            std::thread::sleep(Duration::from_millis(5));
        }
        job.stop.store(true, Ordering::Relaxed);
        runner.join().unwrap().unwrap();
        let (paused_at, saved) = {
            let item = job.item();
            (item.done, item.segments.clone())
        };
        assert!(paused_at > 0 && paused_at < data.len() as u64);
        assert_eq!(fetched(&saved), paused_at, "progress matches the ranges");
        assert!(part_path(&path).exists() && !path.exists());
        // As after a restart: the item comes back from disk.
        let json = serde_json::to_string(&*job.item()).unwrap();
        let back: Item = serde_json::from_str(&json).unwrap();
        let resumed = Job::new(back);
        run_file(&resumed).unwrap();
        assert!(std::fs::read(&path).unwrap() == *data, "resumed file differs");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
