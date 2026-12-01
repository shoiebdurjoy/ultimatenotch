//! Live wallpaper: a video you choose plays, muted and looping, behind the
//! desktop icons. It is paused whenever a maximized or fullscreen window
//! covers the desktop (checked every two seconds, one cheap call), so the
//! video only decodes while you can see it.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

pub const LABEL: &str = "wallpaper";
const CHECK: Duration = Duration::from_secs(2);
/// Video files the page can play.
const VIDEOS: [&str; 3] = ["mp4", "webm", "mov"];

static WATCHING: AtomicBool = AtomicBool::new(false);

pub fn is_video(path: &str) -> bool {
    PathBuf::from(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| VIDEOS.iter().any(|v| v.eq_ignore_ascii_case(e)))
}

/// The page's address for a video: the app's own page, the file through
/// the asset protocol (allowed for this one file only).
fn page_url(path: &str) -> String {
    let encoded: String = path
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect();
    format!("wallpaper.html?src={encoded}")
}

/// Starts (or changes) the wallpaper; an empty path stops it.
#[tauri::command]
pub fn wallpaper_set(app: AppHandle, path: String) -> Result<(), String> {
    if let Some(old) = app.get_webview_window(LABEL) {
        let _ = old.destroy();
    }
    if path.is_empty() {
        return Ok(());
    }
    if !is_video(&path) || !std::path::Path::new(&path).is_file() {
        return Err("choose an .mp4, .webm or .mov file".into());
    }
    app.asset_protocol_scope()
        .allow_file(&path)
        .map_err(|e| e.to_string())?;
    let monitor = app
        .primary_monitor()
        .map_err(|e| e.to_string())?
        .ok_or("no screen")?;
    let (pos, size) = (monitor.position(), monitor.size());
    let window = WebviewWindowBuilder::new(&app, LABEL, WebviewUrl::App(page_url(&path).into()))
        .title("Ultimate Notch wallpaper")
        .decorations(false)
        .resizable(false)
        .skip_taskbar(true)
        .focused(false)
        .visible(false)
        .build()
        .map_err(|e| e.to_string())?;
    window
        .set_position(tauri::PhysicalPosition::new(pos.x, pos.y))
        .map_err(|e| e.to_string())?;
    window
        .set_size(tauri::PhysicalSize::new(size.width, size.height))
        .map_err(|e| e.to_string())?;
    crate::platform::attach_to_desktop(&window)?;
    window.show().map_err(|e| e.to_string())?;
    watch(&app);
    Ok(())
}

/// Pauses the video while a maximized or fullscreen window hides it.
fn watch(app: &AppHandle) {
    if WATCHING.swap(true, Ordering::Relaxed) {
        return;
    }
    let app = app.clone();
    let _ = std::thread::Builder::new()
        .name("quiera-wallpaper".into())
        .spawn(move || {
            crate::platform::lower_thread_priority();
            let mut playing = true;
            loop {
                std::thread::sleep(CHECK);
                let Some(window) = app.get_webview_window(LABEL) else {
                    WATCHING.store(false, Ordering::Relaxed);
                    return;
                };
                let hidden = crate::platform::desktop_covered() || crate::system::get_fullscreen();
                if hidden == playing {
                    playing = !hidden;
                    let js = if playing { "window.wallPlay&&wallPlay()" } else { "window.wallPause&&wallPause()" };
                    let _ = window.eval(js);
                }
            }
        });
}

/// Restores the wallpaper chosen in the settings, at start.
pub fn restore(app: &AppHandle) {
    let path = crate::settings::get().widgets.wallpaper;
    if !path.is_empty()
        && let Err(e) = wallpaper_set(app.clone(), path)
    {
        log::warn!("could not restore the live wallpaper: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_videos_and_a_safe_page_address() {
        assert!(is_video(r"C:\Videos\rain.MP4"));
        assert!(!is_video(r"C:\Windows\system32\cmd.exe"));
        assert_eq!(page_url(r"C:\a b\x.mp4"), "wallpaper.html?src=C%3A%5Ca%20b%5Cx.mp4");
    }
}
