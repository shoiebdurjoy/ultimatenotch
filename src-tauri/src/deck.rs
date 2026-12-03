//! The phone Deck: any phone (iPhone Safari, Android Chrome) controls the
//! PC and Ultimate Notch: the notch's tools, a trackpad, keys, apps, power.
//! A page on the local network, reached by a QR code: no app, no account.
//! Scanned once, the link keeps working (after restarts too) until the user
//! unlinks it; only with its random token, and only on the same Wi-Fi.
//! The page asks for news only while it is open on the phone.
//!
//! The page batches finger moves (about 60 a second, only while a finger
//! or a flick's glide is moving) into small requests, in sixteenths of a
//! point after a Mac-like acceleration curve; the PC scales them to the
//! monitor under the pointer.

use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use crate::share::{self, PhoneLink};

/// Shown to the settings as the link's lifetime: it does not expire.
const LIFETIME: Duration = Duration::from_secs(10 * 365 * 24 * 60 * 60);
/// A single request never moves the pointer further than this.
const MAX_STEP: i32 = 400;
/// Moves come in sixteenths of a point.
const MAX_MOVE: i32 = MAX_STEP * 16;

use crate::deck_auth::Pair;

/// What a request proves: its time, nonce and signature (headers, or the
/// query for links the phone opens directly).
pub struct Proof<'a> {
    pub time: &'a str,
    pub nonce: &'a str,
    pub signature: &'a str,
}

static APP: std::sync::OnceLock<tauri::AppHandle> = std::sync::OnceLock::new();

/// Where the pairing is kept (id and secret), so it survives restarts.
fn pair_file() -> Option<std::path::PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|d| std::path::PathBuf::from(d).join("Ultimate Notch").join("deck-pair"))
}

/// At start: a phone paired before keeps working. The old unsigned link
/// (deck-token) is dropped: its phone scans the new code once.
pub fn start(app: &tauri::AppHandle) {
    let _ = APP.set(app.clone());
    if let Some(old) = pair_file().and_then(|f| f.parent().map(|d| d.join("deck-token"))) {
        let _ = std::fs::remove_file(old);
    }
    if let Some(pair) = pair_file().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|l| Pair::from_line(&l)) {
        *link() = Some(pair);
        share::start_server();
    }
}

/// The pairing, when a phone is paired.
pub fn pair() -> Option<Pair> {
    link().clone()
}

/// Whether a request carries the paired phone's signature, fresh and once.
pub fn verified(id: &str, method: &str, target: &str, proof: &Proof) -> bool {
    let Some(pair) = pair() else { return false };
    share::same_token(&pair.id, id) && crate::deck_auth::verify(&pair, method, target, proof.time, proof.nonce, proof.signature)
}

/// The PC's network name, which phones resolve on their own (mDNS): the
/// link then survives the router giving the PC a new address.
#[allow(dead_code)]
fn name_host(port: u16) -> String {
    std::env::var("COMPUTERNAME")
        .ok()
        .filter(|n| n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
        .map(|n| format!("{}.local:{port}", n.to_ascii_lowercase()))
        .unwrap_or_default()
}

static LINK: LazyLock<Mutex<Option<Pair>>> = LazyLock::new(Mutex::default);

fn link() -> std::sync::MutexGuard<'static, Option<Pair>> {
    LINK.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the phone asks the PC to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeckInput {
    Move(i32, i32),
    Click { right: bool },
    Down { right: bool },
    Up { right: bool },
    Scroll(i32),
    PlayPause,
    Next,
    Previous,
    VolumeUp,
    VolumeDown,
    Mute,
    /// A named key or shortcut.
    Key(Key),
    Lock,
    ScreenOff,
}

/// Keys and shortcuts the phone can press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Enter,
    Backspace,
    Escape,
    Tab,
    Space,
    Up,
    Down,
    Left,
    Right,
    AltTab,
    ShowDesktop,
    Copy,
    Paste,
    Undo,
    SelectAll,
    CloseWindow,
    Fullscreen,
}

fn key_of(name: &str) -> Option<Key> {
    Some(match name {
        "enter" => Key::Enter,
        "backspace" => Key::Backspace,
        "esc" => Key::Escape,
        "tab" => Key::Tab,
        "space" => Key::Space,
        "up" => Key::Up,
        "down" => Key::Down,
        "left" => Key::Left,
        "right" => Key::Right,
        "alttab" => Key::AltTab,
        "desktop" => Key::ShowDesktop,
        "copy" => Key::Copy,
        "paste" => Key::Paste,
        "undo" => Key::Undo,
        "all" => Key::SelectAll,
        "close" => Key::CloseWindow,
        "full" => Key::Fullscreen,
        _ => return None,
    })
}

/// A parameter the phone sent sealed (`e`): typed text, clipboard, links
/// travel encrypted and authenticated; None if altered or not sealed.
fn sealed_text(query: &str) -> Option<String> {
    let raw = query.split('&').filter_map(|kv| kv.split_once('=')).find(|(k, _)| *k == "e")?.1;
    let bytes = pair()?.open(&crate::downloads::percent_decode(raw))?;
    String::from_utf8(bytes).ok()
}

/// A query's text value, percent-decoded (`+` is a space).
fn query_text(query: &str, key: &str) -> Option<String> {
    let raw = query.split('&').filter_map(|kv| kv.split_once('=')).find(|(k, _)| *k == key)?.1;
    Some(crate::downloads::percent_decode(&raw.replace('+', " ")))
}

/// The Dock's apps, found among the Start menu's, for the phone's Apps panel.
fn deck_apps() -> Vec<crate::launcher::LaunchApp> {
    type Cached = Option<(Instant, Vec<crate::launcher::LaunchApp>)>;
    static CACHE: LazyLock<Mutex<Cached>> = LazyLock::new(Mutex::default);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, apps)) = cache.as_ref()
        && at.elapsed() < Duration::from_secs(600)
    {
        return apps.clone();
    }
    let all = crate::platform::list_apps();
    let names = crate::settings::get().widgets.dock_apps;
    let picked: Vec<_> = names
        .iter()
        .filter_map(|n| {
            let n = n.to_lowercase();
            all.iter().find(|a| a.name.to_lowercase() == n).or_else(|| all.iter().find(|a| a.name.to_lowercase().starts_with(&n))).cloned()
        })
        .take(12)
        .collect();
    *cache = Some((Instant::now(), picked.clone()));
    picked
}

#[tauri::command]
pub fn deck_start() -> Result<PhoneLink, String> {
    let (ip, port) = share::server_address()?;
    // The same link every time: a phone that scanned it once stays linked.
    let pair = {
        let mut linked = link();
        match linked.as_ref() {
            Some(p) => p.clone(),
            None => {
                let pair = Pair::new()?;
                let file = pair_file().ok_or("no app folder")?;
                if let Some(dir) = file.parent() {
                    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
                }
                std::fs::write(&file, pair.to_line()).map_err(|e| format!("could not save the phone link: {e}"))?;
                *linked = Some(pair.clone());
                log::info!("deck: a phone was paired");
                pair
            }
        }
    };
    // The secret rides in the fragment (#), which browsers never send.
    let url = format!("http://{ip}:{port}/d/{}#k={}", pair.id, pair.key_hex());
    let token = pair.id.clone();
    let (qr_size, qr_path) = share::qr_code(&url)?;
    Ok(PhoneLink {
        token,
        url,
        qr_size,
        qr_path,
        expires_in_secs: LIFETIME.as_secs(),
    })
}

/// Largest file a phone may send at once.
pub const MAX_UPLOAD: u64 = 4 * 1024 * 1024 * 1024;

/// Where files from the phone land: a folder of their own in Downloads.
pub fn phone_dir() -> std::path::PathBuf {
    std::env::var_os("USERPROFILE")
        .map_or_else(std::env::temp_dir, |h| std::path::PathBuf::from(h).join("Downloads"))
        .join("Ultimate Notch Phone")
}

/// Saves a file the phone sends (streamed to disk as it arrives, never all
/// in memory), then puts it on the shelf. A part file until complete.
pub fn receive(reader: &mut impl std::io::Read, length: u64, name: &str) -> Result<std::path::PathBuf, String> {
    if length == 0 || length > MAX_UPLOAD {
        return Err("empty or too large".into());
    }
    let dir = phone_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = crate::downloads::free_path(&dir, &crate::downloads::clean_name(name));
    let part = path.with_extension("part-from-phone");
    let mut file = std::fs::File::create(&part).map_err(|e| e.to_string())?;
    let copied = std::io::copy(&mut std::io::Read::take(&mut *reader, length), &mut file).map_err(|e| e.to_string())?;
    drop(file);
    if copied != length {
        let _ = std::fs::remove_file(&part);
        return Err("the phone stopped sending".into());
    }
    std::fs::rename(&part, &path).map_err(|e| e.to_string())?;
    if let Some(app) = APP.get() {
        crate::shelf::add_paths(app, vec![path.clone()]);
    }
    Ok(path)
}

/// Unlinks every phone: the link stops working; a new code makes a new one.
#[tauri::command]
pub fn deck_stop() {
    *link() = None;
    if let Some(file) = pair_file() {
        let _ = std::fs::remove_file(file);
    }
}

/// CPU, memory and GPU load from the last sample: each `/state` costs a
/// subtraction, not a new GPU query or a sleep.
fn cheap_load() -> crate::game::GameStats {
    struct Sample {
        cpu: Option<(u64, u64)>,
        gpu: Option<crate::companion::pcwatch::GpuReader>,
    }
    static LAST: Mutex<Option<Sample>> = Mutex::new(None);
    let mut guard = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let sample = guard.get_or_insert_with(|| Sample { cpu: None, gpu: crate::companion::gpu_reader() });
    let now = crate::platform::cpu_times();
    let cpu = sample.cpu.zip(now).and_then(|(b, n)| crate::game::cpu_percent(b, n));
    sample.cpu = now;
    crate::game::GameStats {
        cpu,
        gpu: sample.gpu.as_mut().and_then(|g| g.read()).map(|p| p.min(100) as u8),
        ram: crate::platform::memory_load().map(|p| p.min(100) as u8),
        gpu_temp: None,
        vram: None,
    }
}

/// The monitor's brightness, read over DDC/CI at most every 15 s (slow,
/// and some monitors flicker when asked often); `fresh` after a change.
fn cached_brightness(fresh: bool) -> Option<u8> {
    static CACHE: Mutex<Option<(Instant, Option<u8>)>> = Mutex::new(None);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    match *cache {
        Some((at, value)) if !fresh && at.elapsed() < Duration::from_secs(15) => value,
        _ => {
            let value = crate::platform::brightness();
            *cache = Some((Instant::now(), value));
            value
        }
    }
}

/// A web link that is safe to hand to Windows: http(s), no spaces, quotes
/// or control characters, and parsed as a real URL.
pub fn safe_web_link(link: &str) -> Option<String> {
    if link.len() > 2048 || link.chars().any(|c| c.is_whitespace() || c.is_control() || c == '"') {
        return None;
    }
    let url = tauri::Url::parse(link).ok()?;
    matches!(url.scheme(), "http" | "https").then(|| url.to_string())
}

static AUDIO_APPS: LazyLock<Mutex<Vec<std::path::PathBuf>>> = LazyLock::new(Mutex::default);

/// Captures the primary monitor scaled to at most `max_w` px wide as a compact RGB PNG.
#[cfg(windows)]
pub fn capture_screen_png(max_w: i32) -> Option<Vec<u8>> {
    use std::ffi::c_void;
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC,
        DeleteObject, GetDC, HALFTONE, ReleaseDC, SRCCOPY, SelectObject, SetStretchBltMode, StretchBlt,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CURSOR_SHOWING, CURSORINFO, DI_NORMAL, DrawIconEx, GetCursorInfo, GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN,
    };
    unsafe {
        let sw = GetSystemMetrics(SM_CXSCREEN);
        let sh = GetSystemMetrics(SM_CYSCREEN);
        if sw <= 0 || sh <= 0 {
            return None;
        }
        let max_w = max_w.clamp(320, 1280);
        let (dw, dh) = if sw > max_w { (max_w, (sh * max_w) / sw) } else { (sw, sh) };
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: dw,
                biHeight: -dh,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        let Ok(dib) = CreateDIBSection(Some(mem), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(mem);
            ReleaseDC(None, screen);
            return None;
        };
        let old = SelectObject(mem, dib.into());
        SetStretchBltMode(mem, HALFTONE);
        let ok = StretchBlt(mem, 0, 0, dw, dh, Some(screen), 0, 0, sw, sh, SRCCOPY).as_bool();
        // Draw the live mouse cursor so remote Pad control is easy to aim.
        let mut ci = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
        if ok && GetCursorInfo(&mut ci).is_ok() && ci.flags == CURSOR_SHOWING && !ci.hCursor.is_invalid() {
            let cx = (ci.ptScreenPos.x * dw) / sw;
            let cy = (ci.ptScreenPos.y * dh) / sh;
            let cur_sz = ((22 * dw) / 960).clamp(14, 24);
            let _ = DrawIconEx(mem, cx, cy, ci.hCursor.into(), cur_sz, cur_sz, 0, None, DI_NORMAL);
        }
        let n = (dw * dh) as usize;
        let bgra = if ok && !bits.is_null() {
            std::slice::from_raw_parts(bits as *const u8, n * 4).to_vec()
        } else {
            Vec::new()
        };
        SelectObject(mem, old);
        let _ = DeleteObject(dib.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        if bgra.is_empty() {
            return None;
        }
        // Pack to 24-bit RGB (no alpha) + fast Sub-filtered PNG: ~10x smaller & faster on mobile.
        let mut rgb = Vec::with_capacity(n * 3);
        for px in bgra.as_chunks::<4>().0 {
            rgb.push(px[2]);
            rgb.push(px[1]);
            rgb.push(px[0]);
        }
        let mut out = Vec::with_capacity(n / 2);
        {
            let mut enc = png::Encoder::new(&mut out, dw as u32, dh as u32);
            enc.set_color(png::ColorType::Rgb);
            enc.set_depth(png::BitDepth::Eight);
            enc.set_compression(png::Compression::Fast);
            enc.set_filter(png::Filter::Sub);
            let mut w = enc.write_header().ok()?;
            w.write_image_data(&rgb).ok()?;
        }
        Some(out)
    }
}

#[cfg(not(windows))]
pub fn capture_screen_png(_max_w: i32) -> Option<Vec<u8>> {
    None
}

/// Everything the phone's Notch panel shows, read now.
fn state() -> serde_json::Value {
    let controls = crate::platform::read_controls();
    let app_audio: Vec<_> = {
        let mut paths = AUDIO_APPS.lock().unwrap_or_else(|e| e.into_inner());
        paths.clear();
        controls
            .apps
            .iter()
            .take(8)
            .enumerate()
            .map(|(i, a)| {
                paths.push(a.path.clone());
                serde_json::json!({ "i": i, "name": a.name, "level": a.level, "muted": a.muted })
            })
            .collect()
    };
    let windows: Vec<_> = crate::platform::app_windows()
        .into_iter()
        .take(10)
        .map(|w| {
            let app = w.exe.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            serde_json::json!({ "id": w.id as i64, "app": app, "title": w.title, "active": w.active })
        })
        .collect();
    let notifications: Vec<_> = crate::notifications::notifications_items().into_iter().filter(|n| !n.gone).take(8).collect();
    let downloads: Vec<_> = crate::downloads::downloads_list().into_iter().take(6).collect();
    let clips: Vec<_> = crate::clipboard::clipboard_items()
        .into_iter()
        .filter(|c| c.kind != crate::clipboard::ClipKind::Image)
        .take(5)
        .map(|c| serde_json::json!({ "id": c.id, "preview": c.preview }))
        .collect();
    let load = cheap_load();
    let media = crate::media::get_media().map(|m| serde_json::json!({ "title": m.title, "artist": m.artist }));
    let downloads: Vec<_> = downloads
        .into_iter()
        .map(|d| serde_json::json!({ "id": d.id, "name": d.name, "state": d.state, "size": d.size, "done": d.done, "speed": d.speed }))
        .collect();
    serde_json::json!({
        "media": media,
        "volume": controls.master.map(|(level, _)| level),
        "muted": controls.master.map(|(_, muted)| muted),
        "appAudio": app_audio,
        "windows": windows,
        "brightness": cached_brightness(false),
        "micMuted": crate::mic::mic_state().muted,
        "power": crate::platform::power_mode(),
        "cpu": load.cpu, "ram": load.ram, "gpu": load.gpu,
        "notifications": notifications,
        "downloads": downloads,
        "clips": clips,
        "shelf": crate::shelf::phone_list(),
        "agents": phone_agents(&crate::agents::agents_sessions()),
        "usage": crate::agents::agents_usage(),
        // Antigravity reports no sessions: the phone shows it while it is in front.
        "antigravity": crate::companion::activity::companion_activity().is_some_and(|a| a.app == "Antigravity"),
    })
}

/// The AI sessions the notch shows, cut to what the phone needs: which
/// agent, which project, what it is doing and since when. No questions,
/// diffs or commands in full: a target is a short line at most.
pub fn phone_agents(sessions: &[crate::agents::Session]) -> Vec<serde_json::Value> {
    // A command line can carry secrets: only a file's or page's last part.
    let shell = |tool: &Option<String>| {
        tool.as_deref().is_some_and(|t| {
            let t = t.to_lowercase();
            ["bash", "shell", "powershell", "exec", "command", "terminal"].iter().any(|k| t.contains(k))
        })
    };
    let short = |s: &crate::agents::Session| {
        if shell(&s.tool) {
            return None;
        }
        let t = s.target.as_deref()?.trim_end_matches(['/', '\\']);
        let last = t.rsplit(['/', '\\']).next().unwrap_or(t);
        Some(last.chars().take(48).collect::<String>())
    };
    sessions
        .iter()
        .take(8)
        .map(|s| {
            serde_json::json!({
                "agent": s.agent, "project": s.project, "state": s.state,
                "tool": s.tool, "target": short(s), "since": s.since,
            })
        })
        .collect()
}

type Reply = (&'static str, &'static str, String);

fn ok() -> Reply {
    ("204 No Content", "text/plain; charset=utf-8", String::new())
}

fn bad() -> Reply {
    ("400 Bad Request", "text/plain; charset=utf-8", String::new())
}

/// Sleep (rundll32) or restart and shut down (shutdown.exe, 5 s grace).
fn run_power(program: &str, args: &[&str]) -> Reply {
    match std::process::Command::new(program).args(args).spawn() {
        Ok(_) => ok(),
        Err(_) => bad(),
    }
}

/// A program in System32 by full path: no other folder's copy is run.
fn system_tool(name: &str) -> String {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    format!(r"{root}\System32\{name}")
}

/// Sleep (not hibernate): powrprof's SetSuspendState, as Start › Sleep does.
#[cfg(windows)]
fn sleep_now() {
    // SAFETY: a plain call: no hibernate, no force, wake timers as set.
    let _ = unsafe { windows::Win32::System::Power::SetSuspendState(false, false, false) };
}

#[cfg(not(windows))]
fn sleep_now() {}

/// A phone whose saved address stopped answering (the router gave the PC
/// a new one) looks for its PC: `GET /d/<id>/here?c=<challenge>`. Only the
/// paired PC can answer, with an HMAC of the challenge and of the address
/// the phone dialled, under the shared secret: a host that relays the
/// real PC's answer gives the PC's address, not its own, and is refused.
/// Unsigned on purpose (the phone is on another address); a HERE never
/// passes as a request (its time is 0, always stale).
pub fn here(target: &str, dialled: &str) -> Option<String> {
    let (path, query) = target.split_once('?')?;
    let id = path.strip_prefix("/d/")?.strip_suffix("/here")?;
    let pair = pair()?;
    if !share::same_token(&pair.id, id) {
        return None;
    }
    let c = query_text(query, "c")?;
    if c.len() < 16 || c.len() > 64 || !c.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(pair.sign("HERE", &format!("/d/{id}/here"), 0, &format!("{c}@{dialled}")))
}

/// The notch's own tools, asked from the phone; None for other actions.
fn tool(action: &str, query: &str) -> Option<Reply> {
    use crate::controls::PowerMode;
    let app = APP.get()?;
    let id = || query_text(query, "i").and_then(|v| v.parse::<u64>().ok());
    let power = |mode| crate::platform::set_power_mode(mode).map_or_else(|_| bad(), |()| ok());
    Some(match action {
        "vol" => query_int(query, "l").map_or_else(bad, |l| crate::platform::set_master_volume(l.clamp(0, 100) as u8).map_or_else(|_| bad(), |()| ok())),
        "bright" => query_int(query, "l").map_or_else(bad, |l| {
            let level = l.clamp(0, 100) as u8;
            std::thread::spawn(move || {
                let _ = crate::platform::set_brightness(level);
                cached_brightness(true);
            });
            ok()
        }),
        "mic" => {
            crate::mic::toggle(app);
            ok()
        }
        "power" => match query_text(query, "m").as_deref() {
            Some("efficiency") => power(PowerMode::Efficiency),
            Some("balanced") => power(PowerMode::Balanced),
            Some("performance") => power(PowerMode::Performance),
            _ => bad(),
        },
        "notif-open" => id().map_or_else(bad, |i| crate::notifications::notification_open(app.clone(), i as u32).map_or_else(|_| bad(), |()| ok())),
        "notif-dismiss" => id().map_or_else(bad, |i| {
            crate::notifications::notification_dismiss(app.clone(), i as u32);
            ok()
        }),
        "dl-pause" => id().map_or_else(bad, |i| {
            crate::downloads::downloads_pause(i);
            ok()
        }),
        "dl-resume" => id().map_or_else(bad, |i| {
            crate::downloads::downloads_resume(i);
            ok()
        }),
        "dl-start" => id().map_or_else(bad, |i| {
            if let Some(item) = crate::downloads::downloads_list().into_iter().find(|d| d.id == i) {
                if item.state == crate::downloads::State::Pending {
                    let folder = std::path::Path::new(&item.path)
                        .parent()
                        .map(|p| p.to_string_lossy().into_owned())
                        .unwrap_or_else(|| crate::downloads::config().folder);
                    tauri::async_runtime::spawn(crate::downloads::downloads_confirm(i, item.name, folder, Some(item.category), true));
                } else {
                    crate::downloads::downloads_resume(i);
                }
            }
            ok()
        }),
        "dl-remove" => id().map_or_else(bad, |i| {
            crate::downloads::downloads_remove(i, false);
            ok()
        }),
        "app-vol" => match (query_int(query, "i"), query_int(query, "l")) {
            (Some(idx), Some(level)) if idx >= 0 => {
                let path = AUDIO_APPS.lock().unwrap_or_else(|e| e.into_inner()).get(idx as usize).cloned();
                path.and_then(|p| crate::platform::set_app_volume(&p, level.clamp(0, 100) as u8).ok())
                    .map_or_else(bad, |()| ok())
            }
            _ => bad(),
        },
        "app-mute" => match (query_int(query, "i"), query_int(query, "m")) {
            (Some(idx), Some(m)) if idx >= 0 => {
                let path = AUDIO_APPS.lock().unwrap_or_else(|e| e.into_inner()).get(idx as usize).cloned();
                path.and_then(|p| crate::platform::set_app_mute(&p, m != 0).ok())
                    .map_or_else(bad, |()| ok())
            }
            _ => bad(),
        },
        "win-focus" => query_text(query, "i")
            .and_then(|v| v.parse::<i64>().ok())
            .map_or_else(bad, |w| crate::dock::dock_focus(w).map_or_else(|_| bad(), |()| ok())),
        "win-close" => query_text(query, "i")
            .and_then(|v| v.parse::<i64>().ok())
            .map_or_else(bad, |w| {
                crate::dock::dock_close_window(w);
                ok()
            }),
        "clip" => match sealed_text(query) {
            Some(t) if !t.is_empty() && t.len() <= 3000 => {
                let done = match APP.get() {
                    Some(app) => crate::clipboard::from_phone(app, t),
                    None => crate::platform::write_clipboard(&crate::clipboard::ClipContent::Text(t)),
                };
                done.map_or_else(|_| bad(), |()| ok())
            }
            _ => bad(),
        },
        "openurl" => match sealed_text(query).as_deref().and_then(safe_web_link) {
            Some(u) => run_power("rundll32.exe", &["url.dll,FileProtocolHandler", &u]),
            None => bad(),
        },
        // After the reply: the phone hears "done" before the PC goes.
        "sleep" => {
            std::thread::spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(800));
                sleep_now();
            });
            ok()
        }
        "restart" => run_power(&system_tool("shutdown.exe"), &["/r", "/t", "10"]),
        "shutdown" => run_power(&system_tool("shutdown.exe"), &["/s", "/t", "10"]),
        // Changed one's mind within the 10 seconds.
        "abort" => run_power(&system_tool("shutdown.exe"), &["/a"]),
        _ => return None,
    })
}

/// A query's integer value: `x=12&y=-3`.
fn query_int(query: &str, key: &str) -> Option<i32> {
    query
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .find(|(k, _)| *k == key)
        .and_then(|(_, v)| v.parse().ok())
}

/// The input a request asks for; None when it asks for nothing known.
pub fn input_of(action: &str, query: &str) -> Option<DeckInput> {
    let clamp = |v: i32| v.clamp(-MAX_STEP, MAX_STEP);
    Some(match action {
        "move" => {
            let fine = |v: i32| v.clamp(-MAX_MOVE, MAX_MOVE);
            DeckInput::Move(fine(query_int(query, "x")?), fine(query_int(query, "y")?))
        }
        "click" => DeckInput::Click { right: false },
        "right" => DeckInput::Click { right: true },
        "down" => DeckInput::Down { right: false },
        "up" => DeckInput::Up { right: false },
        "rdown" => DeckInput::Down { right: true },
        "rup" => DeckInput::Up { right: true },
        "scroll" => DeckInput::Scroll(clamp(query_int(query, "y")?)),
        "play" => DeckInput::PlayPause,
        "next" => DeckInput::Next,
        "prev" => DeckInput::Previous,
        "volup" => DeckInput::VolumeUp,
        "voldown" => DeckInput::VolumeDown,
        "mute" => DeckInput::Mute,
        "key" => DeckInput::Key(key_of(&query_text(query, "k")?)?),
        "lock" => DeckInput::Lock,
        "screenoff" => DeckInput::ScreenOff,
        _ => return None,
    })
}

/// `/d/<token>` (the page) and `POST /d/<token>/<action>?…` (an input).
pub fn route(method: &str, target: &str, french: bool, proof: &Proof) -> Option<(&'static str, &'static str, String)> {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut parts = path.trim_matches('/').split('/');
    if parts.next() != Some("d") {
        return None;
    }
    let id = parts.next()?;
    let (first, second) = (parts.next(), parts.next());
    // The page and its PWA manifest hold no secret: served to the paired id.
    // Anything else must be signed by the phone that holds the secret.
    let page_only = method == "GET" && (first.is_none() || (first == Some("manifest.json") && second.is_none()));
    let paired = pair().is_some_and(|p| share::same_token(&p.id, id));
    if !paired || (!page_only && !verified(id, method, target, proof)) {
        return None;
    }
    // The notch's tools first; each runs once.
    if method == "POST"
        && second.is_none()
        && let Some(action) = first
        && let Some(reply) = tool(action, query)
    {
        return Some(reply);
    }
    Some(match (method, first, second) {
        ("GET", None, _) => ("200 OK", "text/html; charset=utf-8", page(french)),
        ("GET", Some("manifest.json"), None) => (
            "200 OK",
            "application/manifest+json; charset=utf-8",
            r##"{"name":"Ultimate Notch","short_name":"Notch Deck","display":"standalone","background_color":"#000000","theme_color":"#000000"}"##.into(),
        ),
        // Encrypted live screenshot of the PC's primary monitor.
        ("GET", Some("screen"), None) => {
            let max_w = query_int(query, "w").unwrap_or(960);
            match (pair(), capture_screen_png(max_w)) {
                (Some(p), Some(png)) => ("200 OK", "text/plain; charset=utf-8", p.seal(&png)),
                _ => ("503 Service Unavailable", "text/plain; charset=utf-8", String::new()),
            }
        }
        // Encrypted: what the PC says stays unreadable to anyone listening.
        ("GET", Some("state"), None) => match pair() {
            Some(p) => ("200 OK", "text/plain; charset=utf-8", p.seal(state().to_string().as_bytes())),
            None => bad(),
        },
        ("GET", Some("apps"), None) => {
            let names: Vec<String> = deck_apps().into_iter().map(|a| a.name).collect();
            match pair() {
                Some(p) => ("200 OK", "text/plain; charset=utf-8", p.seal(serde_json::to_string(&names).unwrap_or_default().as_bytes())),
                None => bad(),
            }
        }
        ("POST", Some("launch"), None) => {
            let app = query_int(query, "i").and_then(|i| deck_apps().into_iter().nth(i.max(0) as usize));
            match app.map(|a| crate::platform::launch_app(&a.id)) {
                Some(Ok(())) => ("204 No Content", "text/plain; charset=utf-8", String::new()),
                _ => ("400 Bad Request", "text/plain; charset=utf-8", String::new()),
            }
        }
        ("POST", Some("type"), None) => match sealed_text(query) {
            Some(text) if !text.is_empty() && text.chars().count() <= 1000 => {
                crate::platform::deck_type(&text);
                ("204 No Content", "text/plain; charset=utf-8", String::new())
            }
            _ => ("400 Bad Request", "text/plain; charset=utf-8", String::new()),
        },
        ("POST", Some("download"), None) => match sealed_text(query).as_deref().and_then(safe_web_link) {
            Some(link) => {
                tauri::async_runtime::spawn(crate::downloads::downloads_add(link, None, None));
                ("204 No Content", "text/plain; charset=utf-8", String::new())
            }
            _ => ("400 Bad Request", "text/plain; charset=utf-8", String::new()),
        },
        ("POST", Some(action), None) => match input_of(action, query) {
            Some(input) => {
                crate::platform::deck_input(input);
                ("204 No Content", "text/plain; charset=utf-8", String::new())
            }
            None => ("400 Bad Request", "text/plain; charset=utf-8", String::new()),
        },
        _ => ("404 Not Found", "text/plain; charset=utf-8", String::new()),
    })
}

fn page(french: bool) -> String {
    let (hint, foot) = if french {
        ("Glisse pour bouger · touche pour cliquer · deux doigts : défiler, ou clic droit", "Ultimate Notch · sur ton Wi-Fi seulement")
    } else {
        ("Slide to move · tap to click · two fingers: scroll, or tap for right-click", "Ultimate Notch · on your Wi-Fi only")
    };
    PAGE.replace("{lang}", if french { "fr" } else { "en" })
        .replace("{hint}", hint)
        .replace("{foot}", foot)
        .replace("{namehost}", "")
}

const PAGE: &str = include_str!("deck_page.html");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_inputs_and_bounds_moves() {
        assert_eq!(input_of("move", "x=5&y=-3"), Some(DeckInput::Move(5, -3)));
        assert_eq!(input_of("move", "x=99999&y=0"), Some(DeckInput::Move(MAX_MOVE, 0)));
        assert_eq!(input_of("scroll", "y=9999"), Some(DeckInput::Scroll(MAX_STEP)));
        assert_eq!(input_of("move", "x=1"), None);
        assert_eq!(input_of("right", ""), Some(DeckInput::Click { right: true }));
        assert_eq!(input_of("scroll", "y=-40"), Some(DeckInput::Scroll(-40)));
        assert_eq!(input_of("format", ""), None);
        assert_eq!(input_of("key", "k=alttab"), Some(DeckInput::Key(Key::AltTab)));
        assert_eq!(input_of("key", "k=format"), None);
        assert_eq!(query_text("t=hello+w%C3%B6rld&x=1", "t").as_deref(), Some("hello wörld"));
    }

    #[test]
    fn only_plain_web_links_are_opened() {
        assert_eq!(safe_web_link("https://example.com/a?b=1").as_deref(), Some("https://example.com/a?b=1"));
        assert!(safe_web_link("http://x\" \"C:\\evil.exe").is_none());
        assert!(safe_web_link("file:///C:/Windows").is_none());
        assert!(safe_web_link("HTTPS://EXAMPLE.COM").is_some(), "case is fine");
        assert!(safe_web_link("javascript:alert(1)").is_none());
    }

    #[test]
    fn an_unknown_token_gets_nothing() {
        let none = Proof { time: "", nonce: "", signature: "" };
        assert!(route("GET", "/d/nope", false, &none).is_none());
        assert!(route("GET", "/x/nope", false, &none).is_none());
        assert!(route("POST", "/d/nope/shutdown", false, &none).is_none(), "unsigned: refused");
    }
}
