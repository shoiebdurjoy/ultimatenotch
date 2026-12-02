//! Desktop widgets, as on a Mac: small cards in liquid glass that sit on
//! the desktop, behind every window and above the wallpaper. Each is a
//! window of its own (`widget.html`), kept at the bottom of the stack, its
//! glass drawn by the composition engine inside it. Dragged, it stays where
//! it was left. A widget's page updates only while it can be seen.

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

use crate::settings::{self, DeskWidget};

const PREFIX: &str = "widget-";

/// A widget's size in CSS pixels: room for the card and its shadow.
pub fn size_of_kind(kind: &str) -> (f64, f64) {
    match kind {
        "clock" | "weather" | "stats" => (188.0, 188.0),
        _ => (368.0, 188.0),
    }
}

fn label(id: &str) -> String {
    let safe: String = id.chars().filter(|c| c.is_ascii_alphanumeric()).take(24).collect();
    format!("{PREFIX}{safe}")
}

/// Where a new widget goes: columns from the screen's right side, a new
/// column once one is full (columns are as wide as the widest widget).
fn auto_place(app: &AppHandle, index: usize, size: (f64, f64)) -> Option<(i32, i32)> {
    let monitor = app.primary_monitor().ok()??;
    let scale = monitor.scale_factor();
    let area = monitor.work_area();
    let rows = (((f64::from(area.size.height) / scale) - 24.0) / 196.0).floor().max(1.0) as usize;
    let (col, row) = (index / rows, index % rows);
    let x = area.position.x + area.size.width as i32 - ((size.0 + 24.0 + col as f64 * 376.0) * scale) as i32;
    let y = area.position.y + ((24.0 + row as f64 * 196.0) * scale) as i32;
    Some((x, y))
}

/// Opens the widgets the settings list, and closes the others.
pub fn sync(app: &AppHandle) {
    let w = settings::get().widgets;
    let wanted = if w.desk_hidden { Vec::new() } else { w.desk };
    let labels: Vec<String> = wanted.iter().map(|w| label(&w.id)).collect();
    for (name, window) in app.webview_windows() {
        if name.starts_with(PREFIX) && !labels.contains(&name) {
            crate::platform::drop_desk_glass(&window);
            let _ = window.destroy();
        }
    }
    for (i, widget) in wanted.iter().enumerate() {
        if app.get_webview_window(&labels[i]).is_some() {
            continue;
        }
        if let Err(e) = open(app, i, widget, &labels[i]) {
            log::warn!("could not show the {} widget: {e}", widget.kind);
        }
    }
}

fn open(app: &AppHandle, index: usize, widget: &DeskWidget, label: &str) -> Result<(), String> {
    let size = size_of_kind(&widget.kind);
    let page = format!("widget.html?kind={}&id={}", widget.kind, widget.id);
    let window = WebviewWindowBuilder::new(app, label, WebviewUrl::App(page.into()))
        .title("Ultimate Notch widget")
        .inner_size(size.0, size.1)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .always_on_bottom(true)
        .skip_taskbar(true)
        .focused(false)
        .visible(false)
        .build()
        .map_err(|e| e.to_string())?;
    // A saved place off every screen (one unplugged): placed again.
    let on_screen = |x: i32, y: i32| {
        app.available_monitors().unwrap_or_default().iter().any(|m| {
            let a = m.work_area();
            x + 40 >= a.position.x && y + 40 >= a.position.y && x < a.position.x + a.size.width as i32 - 40 && y < a.position.y + a.size.height as i32 - 40
        })
    };
    let at = match (widget.x, widget.y) {
        (Some(x), Some(y)) if on_screen(x, y) => Some((x, y)),
        _ => auto_place(app, index, size),
    };
    if let Some((x, y)) = at {
        window.set_position(tauri::PhysicalPosition::new(x, y)).map_err(|e| e.to_string())?;
    }
    window.show().map_err(|e| e.to_string())
}

/// Shows or hides every desktop widget at once (the tray's switch).
pub fn toggle(app: &AppHandle) {
    if let Err(e) = settings::update(app, |s| s.widgets.desk_hidden = !s.widgets.desk_hidden) {
        log::warn!("could not switch the widgets: {e}");
    }
}

/// The glass under a widget's card (CSS pixels of its window).
#[tauri::command]
pub fn desk_glass(window: tauri::WebviewWindow, x: f64, y: f64, width: f64, height: f64, radius: f64) {
    let scale = window.scale_factor().unwrap_or(1.0);
    let px = |v: f64| (v * scale).round() as i32;
    crate::platform::place_desk_glass(&window, px(x), px(y), px(width), px(height), px(radius));
}

/// A widget was dragged: its place is kept.
#[tauri::command]
pub fn desk_moved(app: AppHandle, window: tauri::WebviewWindow) -> Result<(), String> {
    let at = window.outer_position().map_err(|e| e.to_string())?;
    let name = window.label().to_owned();
    settings::update(&app, |s| {
        if let Some(w) = s.widgets.desk.iter_mut().find(|w| label(&w.id) == name) {
            w.x = Some(at.x);
            w.y = Some(at.y);
        }
    })
}

/// Whether the desktop is hidden now (a maximized or full-screen window):
/// widgets skip their updates then.
#[tauri::command]
pub fn desk_covered() -> bool {
    crate::platform::desktop_covered() || crate::system::get_fullscreen()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_keep_only_safe_characters() {
        assert_eq!(label("a1-b/2"), "widget-a1b2");
    }

    #[test]
    fn wide_kinds_get_wide_windows() {
        assert!(size_of_kind("calendar").0 > size_of_kind("clock").0);
    }
}
