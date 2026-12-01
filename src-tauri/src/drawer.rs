//! The web drawer: a site you pin (a chat, a dashboard, a wiki) opens in a
//! rounded window that drops from under the island, over anything, even a
//! game, and folds away again. The page runs in its own web view with no
//! access to Ultimate Notch (no IPC: it is not in any capability), so a site can
//! never reach the island's commands.
//!
//! One window is made on first use and kept hidden afterwards: reopening
//! is instant, and an unused drawer costs nothing but its sleeping page
//! (WebView2 suspends hidden pages).

use std::sync::Mutex;

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

pub const LABEL: &str = "drawer";
const WIDTH: f64 = 420.0;
const HEIGHT: f64 = 600.0;
/// Below the island's resting pill.
const GAP_TOP: f64 = 44.0;

/// The site shown now, so a second click on it folds the drawer.
static OPEN: Mutex<Option<String>> = Mutex::new(None);

/// Only real web pages: no `file:`, `javascript:` or app schemes.
pub fn is_web_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    (lower.starts_with("https://") || lower.starts_with("http://")) && url.len() <= 2048
}

/// Opens `url` in the drawer, or folds it when it already shows that site.
/// Returns whether the drawer is now open.
#[tauri::command]
pub fn drawer_toggle(app: AppHandle, url: String) -> Result<bool, String> {
    if !is_web_url(&url) {
        return Err("only http(s) pages".into());
    }
    let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(window) = app.get_webview_window(LABEL) {
        if open.as_deref() == Some(url.as_str()) && window.is_visible().unwrap_or(false) {
            let _ = window.hide();
            *open = None;
            return Ok(false);
        }
        let parsed = tauri::Url::parse(&url).map_err(|e| e.to_string())?;
        window.navigate(parsed).map_err(|e| e.to_string())?;
        place(&app, &window)?;
        window.show().map_err(|e| e.to_string())?;
        let _ = window.set_focus();
        *open = Some(url);
        return Ok(true);
    }
    let parsed = tauri::Url::parse(&url).map_err(|e| e.to_string())?;
    let window = WebviewWindowBuilder::new(&app, LABEL, WebviewUrl::External(parsed))
        .title("Ultimate Notch")
        .inner_size(WIDTH, HEIGHT)
        .decorations(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible(false)
        .build()
        .map_err(|e| e.to_string())?;
    crate::platform::round_window(&window);
    place(&app, &window)?;
    window.show().map_err(|e| e.to_string())?;
    let _ = window.set_focus();
    // Clicking elsewhere folds it, like a menu.
    let for_blur = window.clone();
    window.on_window_event(move |event| {
        if let tauri::WindowEvent::Focused(false) = event {
            let _ = for_blur.hide();
            *OPEN.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
    });
    *open = Some(url);
    Ok(true)
}

#[tauri::command]
pub fn drawer_close(app: AppHandle) {
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.hide();
    }
    *OPEN.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Centred under the island, on the island's monitor.
fn place(app: &AppHandle, drawer: &tauri::WebviewWindow) -> Result<(), String> {
    let island = app
        .get_webview_window(crate::island::LABEL)
        .ok_or("no island")?;
    let pos = island.outer_position().map_err(|e| e.to_string())?;
    let size = island.outer_size().map_err(|e| e.to_string())?;
    let scale = island.scale_factor().map_err(|e| e.to_string())?;
    let x = f64::from(pos.x) + f64::from(size.width) / 2.0 - WIDTH * scale / 2.0;
    let y = f64::from(pos.y) + GAP_TOP * scale;
    drawer
        .set_position(tauri::PhysicalPosition::new(x.round() as i32, y.round() as i32))
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_pages_open() {
        assert!(is_web_url("https://chat.openai.com"));
        assert!(is_web_url("http://192.168.1.4:8080/"));
        assert!(!is_web_url("file:///C:/Windows/win.ini"));
        assert!(!is_web_url("javascript:alert(1)"));
        assert!(!is_web_url("quiera-app://x"));
    }
}
