//! A careful PC cleaner: only caches and leftovers Windows and apps rebuild
//! on their own (old temporary files, crash dumps, error reports, package
//! caches, browser caches, the Recycle Bin).
//!
//! Each kind has fixed root folders; only files below a root are deleted,
//! never a root itself, never through a link or junction (a link could lead
//! anywhere), and every path is checked again, resolved, right before it
//! goes. Files in use are passed over. Walks are capped in files and time
//! so a huge folder cannot hang the island.

use std::fs::{self, Metadata};
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use serde::Serialize;

use crate::platform;

/// One kind of thing to clean. Mirrors `CleanItem` in `src/ipc/tools.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanItem {
    pub id: String,
    pub bytes: u64,
    pub files: u64,
    /// Ticked by default: nothing of value is lost.
    pub safe: bool,
    /// The app that must be closed first ("Chrome").
    pub needs_closed: Option<String>,
}

/// Mirrors `CleanResult` in `src/ipc/tools.ts`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanResult {
    pub freed: u64,
    /// Files left: in use, refused, or past the cap.
    pub skipped: u64,
}

/// A browser whose caches are only cleaned while it is closed.
struct Browser {
    label: &'static str,
    process: &'static str,
    /// Its `User Data` folder, below `%LOCALAPPDATA%`.
    user_data: &'static [&'static str],
}

struct Kind {
    id: &'static str,
    safe: bool,
    /// Only files untouched this long (temporary files may be in use).
    min_age: Duration,
    browser: Option<Browser>,
}

const DAY: Duration = Duration::from_secs(24 * 3600);
const KINDS: &[Kind] = &[
    Kind {
        id: "temp",
        safe: true,
        min_age: DAY,
        browser: None,
    },
    Kind {
        id: "crashdumps",
        safe: true,
        min_age: Duration::ZERO,
        browser: None,
    },
    Kind {
        id: "wer",
        safe: true,
        min_age: Duration::ZERO,
        browser: None,
    },
    Kind {
        id: "npm",
        safe: true,
        min_age: Duration::ZERO,
        browser: None,
    },
    Kind {
        id: "pip",
        safe: true,
        min_age: Duration::ZERO,
        browser: None,
    },
    Kind {
        id: "chrome",
        safe: false,
        min_age: Duration::ZERO,
        browser: Some(Browser {
            label: "Chrome",
            process: "chrome.exe",
            user_data: &["Google", "Chrome", "User Data"],
        }),
    },
    Kind {
        id: "edge",
        safe: false,
        min_age: Duration::ZERO,
        browser: Some(Browser {
            label: "Edge",
            process: "msedge.exe",
            user_data: &["Microsoft", "Edge", "User Data"],
        }),
    },
];
const RECYCLE: &str = "recycle";

/// A walk stops after this many files, or this long, per kind.
const MAX_FILES: u64 = 200_000;
const SCAN_TIME: Duration = Duration::from_secs(10);
const CLEAN_TIME: Duration = Duration::from_secs(60);
/// The cache folders of a browser profile.
const BROWSER_CACHES: [&str; 3] = ["Cache", "Code Cache", "GPUCache"];

/// One scan or clean at a time.
static BUSY: Mutex<()> = Mutex::new(());

/// Whether `path` lies strictly below `root` (both already resolved): never
/// the root itself, never by a `..` that would climb back out.
fn inside(root: &Path, path: &Path) -> bool {
    path != root
        && path.starts_with(root)
        && path
            .components()
            .all(|c| !matches!(c, Component::ParentDir | Component::CurDir))
}

/// Whether a file last written or created at `newest` is old enough to go.
/// Unknown or future times are kept, unless any age will do.
fn old_enough(newest: Option<SystemTime>, now: SystemTime, min_age: Duration) -> bool {
    min_age.is_zero()
        || newest
            .and_then(|t| now.duration_since(t).ok())
            .is_some_and(|age| age >= min_age)
}

/// The later of its write and creation times: an archive extracted a
/// minute ago keeps old write times, but was created just now.
fn newest(meta: &Metadata) -> Option<SystemTime> {
    match (meta.modified().ok(), meta.created().ok()) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    }
}

/// A link, junction or other reparse point: never followed, never deleted.
fn is_link(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    meta.file_type().is_symlink()
}

/// A temporary folder that really is one: named Temp or tmp (or a session's
/// numbered folder in one), and not a drive's root. A `%TEMP%` set to `C:\`
/// must never be swept.
fn plausible_temp(path: &Path) -> bool {
    let names: Vec<String> = path
        .components()
        .filter_map(|c| match c {
            Component::Normal(n) => Some(n.to_string_lossy().to_lowercase()),
            _ => None,
        })
        .collect();
    let is_temp = |n: &String| n == "temp" || n == "tmp";
    match names.as_slice() {
        [_, .., last] if is_temp(last) => true,
        [.., temp, last] if is_temp(temp) => last.chars().all(|c| c.is_ascii_digit()),
        _ => false,
    }
}

fn env_dir(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn local() -> Option<PathBuf> {
    env_dir("LOCALAPPDATA")
}

fn join(base: Option<PathBuf>, parts: &[&str]) -> Option<PathBuf> {
    base.map(|b| parts.iter().fold(b, |p, part| p.join(part)))
}

/// The cache folders of each profile of a browser.
fn browser_roots(browser: &Browser) -> Vec<PathBuf> {
    let Some(user_data) = join(local(), browser.user_data) else {
        return Vec::new();
    };
    let Ok(read) = fs::read_dir(&user_data) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in read.flatten() {
        if entry.metadata().is_ok_and(|m| m.is_dir() && !is_link(&m)) {
            out.extend(BROWSER_CACHES.iter().map(|c| entry.path().join(c)));
        }
    }
    out
}

/// A kind's root folders as written, before checking.
fn candidate_roots(kind: &Kind) -> Vec<PathBuf> {
    if let Some(browser) = &kind.browser {
        return browser_roots(browser);
    }
    let local = local();
    let roaming = env_dir("APPDATA");
    let windows = join(local.clone(), &["Microsoft", "Windows"]);
    match kind.id {
        "temp" => vec![env_dir("TEMP"), join(local, &["Temp"])],
        "crashdumps" => vec![join(local, &["CrashDumps"])],
        "wer" => vec![
            join(windows.clone(), &["WER", "ReportArchive"]),
            join(windows, &["WER", "ReportQueue"]),
        ],
        "npm" => vec![
            join(local, &["npm-cache", "_cacache"]),
            join(roaming, &["npm-cache"]),
        ],
        "pip" => vec![join(local, &["pip", "cache"])],
        _ => Vec::new(),
    }
    .into_iter()
    .flatten()
    .collect()
}

/// A kind's roots that exist: resolved, real folders (not links), once each.
fn roots(kind: &Kind) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for root in candidate_roots(kind) {
        let Ok(meta) = fs::symlink_metadata(&root) else {
            continue;
        };
        if !meta.is_dir() || is_link(&meta) {
            continue;
        }
        let Ok(root) = fs::canonicalize(&root) else {
            continue;
        };
        if kind.id == "temp" && !plausible_temp(&root) {
            log::warn!("not cleaning a temporary folder that does not look like one");
            continue;
        }
        // %TEMP% is usually %LOCALAPPDATA%\Temp: counted once.
        if out.iter().any(|r| root.starts_with(r)) {
            continue;
        }
        out.retain(|r| !r.starts_with(&root));
        out.push(root);
    }
    out
}

/// What a walk may still spend.
struct Budget {
    files: u64,
    until: Instant,
}

impl Budget {
    fn new(time: Duration) -> Budget {
        Budget {
            files: MAX_FILES,
            until: Instant::now() + time,
        }
    }

    fn spent(&self) -> bool {
        self.files == 0 || Instant::now() >= self.until
    }
}

/// Visits the files below `root` old enough to go, with their size; returns
/// the folders below it old enough too, parents before children. Links and
/// junctions are neither visited nor entered.
fn walk(
    root: &Path,
    min_age: Duration,
    now: SystemTime,
    budget: &mut Budget,
    mut file: impl FnMut(&Path, u64),
) -> Vec<PathBuf> {
    let mut folders = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(read) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in read.flatten() {
            if budget.spent() {
                return folders;
            }
            // Read from the listing: a link is seen as itself, not followed.
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if is_link(&meta) {
                continue;
            }
            let path = entry.path();
            if meta.is_dir() {
                if old_enough(newest(&meta), now, min_age) {
                    folders.push(path.clone());
                }
                stack.push(path);
            } else if meta.is_file() && old_enough(newest(&meta), now, min_age) {
                budget.files -= 1;
                file(&path, meta.len());
            }
        }
    }
    folders
}

/// Deletes one file after checking it again: a real file, resolved below
/// the root. Its size when it went.
fn delete_file(root: &Path, path: &Path) -> Option<u64> {
    let meta = fs::symlink_metadata(path).ok()?;
    if is_link(&meta) || !meta.is_file() {
        return None;
    }
    let resolved = fs::canonicalize(path).ok()?;
    if !inside(root, &resolved) {
        return None;
    }
    fs::remove_file(&resolved).ok()?;
    Some(meta.len())
}

/// Removes a folder left empty (never the root); one still holding
/// something stays, as does one in use.
fn delete_empty_folder(root: &Path, path: &Path) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return;
    };
    if is_link(&meta) || !meta.is_dir() {
        return;
    }
    if let Ok(resolved) = fs::canonicalize(path)
        && inside(root, &resolved)
    {
        let _ = fs::remove_dir(&resolved);
    }
}

fn scan_kind(kind: &Kind, now: SystemTime) -> Option<CleanItem> {
    let roots = roots(kind);
    if roots.is_empty() {
        return None;
    }
    let (mut files, mut bytes) = (0u64, 0u64);
    let mut budget = Budget::new(SCAN_TIME);
    for root in &roots {
        walk(root, kind.min_age, now, &mut budget, |_, size| {
            files += 1;
            bytes += size;
        });
    }
    Some(CleanItem {
        id: kind.id.to_owned(),
        bytes,
        files,
        safe: kind.safe,
        needs_closed: kind.browser.as_ref().map(|b| b.label.to_owned()),
    })
}

fn clean_kind(kind: &Kind, now: SystemTime) -> CleanResult {
    let mut result = CleanResult::default();
    let refused = kind
        .browser
        .as_ref()
        .is_some_and(|b| platform::process_running(b.process));
    for root in roots(kind) {
        let mut budget = Budget::new(CLEAN_TIME);
        if refused {
            // Its files are counted, not touched.
            walk(&root, kind.min_age, now, &mut budget, |_, _| {
                result.skipped += 1
            });
            continue;
        }
        let folders = walk(
            &root,
            kind.min_age,
            now,
            &mut budget,
            |path, _| match delete_file(&root, path) {
                Some(size) => result.freed += size,
                None => result.skipped += 1,
            },
        );
        // Children before their parents.
        for folder in folders.iter().rev() {
            delete_empty_folder(&root, folder);
        }
    }
    result
}

fn scan() -> Vec<CleanItem> {
    let _one_at_a_time = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    let now = SystemTime::now();
    let mut items: Vec<CleanItem> = KINDS.iter().filter_map(|k| scan_kind(k, now)).collect();
    if let Some((bytes, files)) = platform::recycle_bin_size() {
        items.push(CleanItem {
            id: RECYCLE.to_owned(),
            bytes,
            files,
            safe: false,
            needs_closed: None,
        });
    }
    items
}

fn clean(ids: &[String]) -> CleanResult {
    let _one_at_a_time = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    let now = SystemTime::now();
    let mut total = CleanResult::default();
    for kind in KINDS.iter().filter(|k| ids.iter().any(|id| id == k.id)) {
        let r = clean_kind(kind, now);
        total.freed += r.freed;
        total.skipped += r.skipped;
    }
    if ids.iter().any(|id| id == RECYCLE)
        && let Some((before, _)) = platform::recycle_bin_size()
    {
        platform::empty_recycle_bin();
        let (after, left) = platform::recycle_bin_size().unwrap_or((before, 0));
        total.freed += before.saturating_sub(after);
        total.skipped += left;
    }
    total
}

/// What could be cleaned, by kind; only kinds whose folders exist. Off the
/// async runtime: a big temporary folder takes a while.
#[tauri::command]
pub async fn companion_clean_scan() -> Vec<CleanItem> {
    tauri::async_runtime::spawn_blocking(scan)
        .await
        .unwrap_or_default()
}

/// Cleans these kinds (ids from the scan; unknown ids are ignored). A
/// browser's caches are left alone while it runs.
#[tauri::command]
pub async fn companion_clean(ids: Vec<String>) -> CleanResult {
    tauri::async_runtime::spawn_blocking(move || clean(&ids))
        .await
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_paths_strictly_below_the_root() {
        let root = Path::new("/data/cache");
        assert!(inside(root, Path::new("/data/cache/a/b.bin")));
        assert!(inside(root, Path::new("/data/cache/x")));
        assert!(!inside(root, Path::new("/data/cache")));
        assert!(!inside(root, Path::new("/data/cache2/x")));
        assert!(!inside(root, Path::new("/data")));
        assert!(!inside(root, Path::new("/other/x")));
        assert!(!inside(root, Path::new("/data/cache/../secret")));
    }

    #[test]
    fn keeps_files_younger_than_the_age() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let hours = |h: u64| Some(now - Duration::from_secs(h * 3600));
        assert!(old_enough(hours(25), now, DAY));
        assert!(old_enough(hours(24), now, DAY));
        assert!(!old_enough(hours(23), now, DAY));
        // Unknown or in the future: kept.
        assert!(!old_enough(None, now, DAY));
        assert!(!old_enough(Some(now + Duration::from_secs(60)), now, DAY));
        // Any age will do.
        assert!(old_enough(None, now, Duration::ZERO));
        assert!(old_enough(hours(0), now, Duration::ZERO));
    }

    #[test]
    fn sweeps_only_folders_that_look_temporary() {
        assert!(plausible_temp(Path::new(r"C:\Users\me\AppData\Local\Temp")));
        assert!(plausible_temp(Path::new("/home/me/tmp")));
        assert!(plausible_temp(Path::new(
            r"C:\Users\me\AppData\Local\Temp\2"
        )));
        assert!(!plausible_temp(Path::new(r"C:\")));
        assert!(!plausible_temp(Path::new("/")));
        assert!(!plausible_temp(Path::new(r"C:\Users\me")));
        assert!(!plausible_temp(Path::new(
            r"C:\Users\me\AppData\Local\Temp\work"
        )));
    }

    #[test]
    fn cleans_below_the_root_only_and_keeps_young_files() {
        let base = std::env::temp_dir().join(format!("quiera-cleaner-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let root = base.join("root");
        fs::create_dir_all(root.join("sub/deeper")).unwrap();
        fs::write(root.join("a.tmp"), b"12345").unwrap();
        fs::write(root.join("sub/deeper/b.tmp"), b"123").unwrap();
        let outside = base.join("outside.txt");
        fs::write(&outside, b"keep").unwrap();
        let root = fs::canonicalize(&root).unwrap();
        let now = SystemTime::now();

        // Everything was just written: an age keeps it all.
        let mut budget = Budget::new(SCAN_TIME);
        let mut seen = 0;
        walk(&root, DAY, now, &mut budget, |_, _| seen += 1);
        assert_eq!(seen, 0);

        let mut budget = Budget::new(SCAN_TIME);
        let mut freed = 0;
        let folders = walk(&root, Duration::ZERO, now, &mut budget, |p, _| {
            freed += delete_file(&root, p).unwrap_or(0);
        });
        for f in folders.iter().rev() {
            delete_empty_folder(&root, f);
        }
        assert_eq!(freed, 8);
        assert!(root.is_dir(), "the root itself stays");
        assert!(!root.join("sub").exists());
        assert!(outside.exists());
        // A path outside the root is refused, even when asked directly.
        assert_eq!(delete_file(&root, &outside), None);
        assert!(outside.exists());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn serializes_as_the_frontend_expects() {
        let item = CleanItem {
            id: "chrome".into(),
            bytes: 10,
            files: 2,
            safe: false,
            needs_closed: Some("Chrome".into()),
        };
        assert_eq!(
            serde_json::to_value(item).unwrap(),
            serde_json::json!({
                "id": "chrome", "bytes": 10, "files": 2, "safe": false, "needsClosed": "Chrome"
            })
        );
    }
}
