//! Page downloads: the video or audio on any page (YouTube, Facebook,
//! Instagram, X, Vimeo, Canva and the many sites yt-dlp knows), joined
//! into one file with its sound, as IDM does.
//!
//! yt-dlp (public domain, github.com/yt-dlp/yt-dlp) is fetched on first use
//! from its official releases and checked against the SHA-256 list that
//! release publishes; a file that does not match is never run. The page's
//! address is passed after `--`, so it can never be read as an option.
//! With ffmpeg on the PC the best video and audio are merged; without it,
//! the best single file that already has both is taken.

use std::io::{BufRead, BufReader, Read};
use std::sync::atomic::AtomicU64;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sha2::{Digest, Sha256};

use super::Job;

const RELEASE: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/";
const EXE: &str = "yt-dlp.exe";
/// Windows: no console window for the helper.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// One fetch of yt-dlp at a time.
static FETCHING: Mutex<()> = Mutex::new(());
/// When a refresh last failed (seconds since 1970): retried after 6 hours.
static FAILED_AT: AtomicU64 = AtomicU64::new(0);

fn now_s() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn tools_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Ultimate Notch").join("tools"))
}

/// The SHA-256 a `SHA2-256SUMS` list gives for `name`, lowercase hex.
pub fn sum_for(list: &str, name: &str) -> Option<String> {
    list.lines().find_map(|l| {
        let (hash, file) = l.split_once(char::is_whitespace)?;
        (file.trim().trim_start_matches('*') == name && hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()))
            .then(|| hash.to_ascii_lowercase())
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// yt-dlp, fetched and verified the first time; refreshed once a week,
/// since sites change and yt-dlp follows them.
fn ytdlp() -> Result<PathBuf, String> {
    let _one = FETCHING.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tools_dir().ok_or("no app folder")?;
    let exe = dir.join(EXE);
    let fresh = std::fs::metadata(&exe)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age < Duration::from_secs(7 * 24 * 3600));
    let backing_off = now_s().saturating_sub(FAILED_AT.load(Ordering::Relaxed)) < 6 * 3600;
    if fresh || (backing_off && exe.exists()) {
        return Ok(exe);
    }
    match fetch(&dir) {
        Ok(()) => Ok(exe),
        Err(e) => {
            log::warn!("yt-dlp refresh: {e}");
            FAILED_AT.store(now_s(), Ordering::Relaxed);
            // Offline: an older, once-verified copy still works for most sites.
            if exe.exists() { Ok(exe) } else { Err(e) }
        }
    }
}

fn fetch(dir: &Path) -> Result<(), String> {
    // Its own agent: an 18 MB file on a slow line needs more than 30 s.
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_body(Some(Duration::from_secs(600)))
        .user_agent(super::UA)
        .build()
        .into();
    let sums = agent
        .get(&format!("{RELEASE}SHA2-256SUMS"))
        .call()
        .map_err(|e| format!("could not reach yt-dlp's releases: {e}"))?
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    let want = sum_for(&sums, EXE).ok_or("yt-dlp's release lists no checksum")?;
    let mut body = Vec::new();
    agent
        .get(&format!("{RELEASE}{EXE}"))
        .call()
        .map_err(|e| format!("could not fetch yt-dlp: {e}"))?
        .body_mut()
        .with_config()
        .limit(64 * 1024 * 1024)
        .reader()
        .read_to_end(&mut body)
        .map_err(|e| e.to_string())?;
    if hex(&Sha256::digest(&body)) != want {
        return Err("yt-dlp did not match its published checksum: not used".into());
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let part = dir.join("yt-dlp.exe.part");
    std::fs::write(&part, &body).map_err(|e| e.to_string())?;
    std::fs::rename(&part, dir.join(EXE)).map_err(|e| e.to_string())
}

/// ffmpeg next to yt-dlp or on the PATH.
fn ffmpeg() -> Option<PathBuf> {
    let local = tools_dir()?.join("ffmpeg.exe");
    if local.exists() {
        return Some(local);
    }
    // Only absolute PATH folders: never the working folder.
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|d| d.is_absolute())
        .map(|d| d.join("ffmpeg.exe"))
        .find(|p| p.exists())
}

/// One progress line: `UN <done> <total> <estimate> <speed>` (yt-dlp
/// prints "NA" for what it does not know).
pub fn progress(line: &str) -> Option<(u64, Option<u64>)> {
    let mut parts = line.strip_prefix("UN ")?.split_whitespace();
    let num = |s: Option<&str>| {
        s.and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite() && *v >= 0.0 && *v < 1e15).map(|v| v as u64)
    };
    let done = num(parts.next())?;
    let total = num(parts.next());
    let estimate = num(parts.next());
    Some((done, total.or(estimate)))
}

/// Runs one page download; Ok(()) also when stopped (pause).
pub fn run(job: &Arc<Job>) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let exe = ytdlp()?;
    let (url, dir) = {
        let item = job.item();
        let dir = Path::new(&item.path).parent().map_or_else(super::downloads_dir, Path::to_path_buf);
        (item.url.clone(), dir)
    };
    let placeholder = job.item().path.clone();
    let mut cmd = Command::new(exe);
    cmd.creation_flags(CREATE_NO_WINDOW)
        .current_dir(tools_dir().ok_or("no app folder")?)
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8")
        // No config or plugin from anywhere: only these options run.
        .args(["--ignore-config", "--no-plugin-dirs", "--encoding", "utf-8"])
        .args(["--no-playlist", "--newline", "--no-colors", "--no-mtime", "--restrict-filenames"])
        .args(["--progress", "--no-simulate", "--progress-template"])
        .arg("download:UN %(progress.downloaded_bytes)s %(progress.total_bytes)s %(progress.total_bytes_estimate)s %(progress.speed)s")
        .args(["--print", "after_move:UNFILE %(filepath)s"])
        .arg("-P")
        .arg(&dir)
        .args(["-o", "%(title).120B [%(id)s].%(ext)s"]);
    match ffmpeg() {
        Some(f) => {
            cmd.args(["-f", "bv*+ba/b", "--merge-output-format", "mp4", "--ffmpeg-location"]).arg(f);
        }
        None => {
            cmd.args(["-f", "b[vcodec!=none][acodec!=none]/b"]);
        }
    }
    cmd.arg("--").arg(&url).stdout(Stdio::piped()).stderr(Stdio::piped()).stdin(Stdio::null());
    let mut child = cmd.spawn().map_err(|e| format!("could not start yt-dlp: {e}"))?;
    let pid = child.id();
    // yt-dlp.exe starts a second process: the whole tree goes on stop.
    let kill_tree = move || {
        let _ = Command::new("taskkill")
            .creation_flags(CREATE_NO_WINDOW)
            .args(["/T", "/F", "/PID", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    };
    let (Some(out), Some(err)) = (child.stdout.take(), child.stderr.take()) else {
        kill_tree();
        let _ = child.wait();
        return Err("no output".into());
    };
    let last_error = Arc::new(Mutex::new(String::new()));
    let errors = Arc::clone(&last_error);
    std::thread::spawn(move || {
        for line in lines(err) {
            if line.starts_with("ERROR") {
                *errors.lock().unwrap_or_else(|e| e.into_inner()) = line.trim_start_matches("ERROR:").trim().chars().take(200).collect();
            }
        }
    });
    let reader_job = Arc::clone(job);
    let reader = std::thread::spawn(move || {
        // A video and its sound are two downloads: their bytes add up.
        let (mut base, mut last) = (0u64, 0u64);
        for line in lines(out) {
            if let Some((done, total)) = progress(&line) {
                if done < last {
                    base = base.saturating_add(last);
                }
                let grew = done.saturating_sub(last);
                last = done;
                reader_job.fetched.fetch_add(grew, Ordering::Relaxed);
                let mut item = reader_job.item();
                item.done = base.saturating_add(done);
                item.size = total.map(|t| base.saturating_add(t));
            } else if let Some(file) = line.strip_prefix("UNFILE ") {
                let path = PathBuf::from(file.trim());
                let mut item = reader_job.item();
                if let Some(name) = path.file_name() {
                    item.name = name.to_string_lossy().into_owned();
                }
                item.size = std::fs::metadata(&path).ok().map(|m| m.len()).or(item.size);
                item.done = item.size.unwrap_or(item.done);
                item.path = path.to_string_lossy().into_owned();
            }
        }
    });
    loop {
        if job.stop.load(Ordering::Relaxed) {
            kill_tree();
            let _ = child.wait();
            return Ok(());
        }
        let status = match child.try_wait() {
            Ok(s) => s,
            Err(e) => {
                kill_tree();
                return Err(e.to_string());
            }
        };
        if let Some(status) = status {
            let _ = reader.join();
            let path = job.item().path.clone();
            return if status.success() && path != placeholder && Path::new(&path).exists() {
                Ok(())
            } else if status.success() {
                Err("yt-dlp finished, but its file was not found".into())
            } else {
                let e = last_error.lock().unwrap_or_else(|e| e.into_inner()).clone();
                Err(if e.is_empty() { "this page's media could not be downloaded".into() } else { e })
            };
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Lines of a pipe, kept going past text that is not UTF-8.
fn lines(pipe: impl Read) -> impl Iterator<Item = String> {
    let mut reader = BufReader::new(pipe);
    std::iter::from_fn(move || {
        let mut buf = Vec::new();
        match (&mut reader).take(64 * 1024).read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(String::from_utf8_lossy(&buf).trim_end().to_owned()),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_checksum_for_the_exe_only() {
        let a = "a".repeat(64);
        let b = "B".repeat(64);
        let list = format!("{a}  yt-dlp\n{b}  yt-dlp.exe\n");
        assert_eq!(sum_for(&list, "yt-dlp.exe"), Some("b".repeat(64)));
        assert_eq!(sum_for("short  yt-dlp.exe", "yt-dlp.exe"), None);
        assert_eq!(sum_for(&list, "nope.exe"), None);
    }

    #[test]
    fn reads_progress_lines() {
        assert_eq!(progress("UN 100 1000 NA 50.5"), Some((100, Some(1000))));
        assert_eq!(progress("UN 100 NA 2000.0 NA"), Some((100, Some(2000))));
        assert_eq!(progress("UN NA NA NA NA"), None);
        assert_eq!(progress("[download] 5%"), None);
        assert_eq!(progress("UN inf NA NA NA"), None);
    }
}
