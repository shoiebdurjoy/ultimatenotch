//! The Dock: a slim notch along the bottom of the screen with a Start
//! button, your pinned apps and the clock, in the island's style. With it
//! on, Windows' own taskbar can auto-hide (it comes back when the Dock is
//! turned off: only a state Ultimate Notch set is ever undone).
//!
//! Windows does not let another app host the taskbar's tray icons or quick
//! settings: those stay in Windows' taskbar, a mouse move away.

use std::sync::atomic::{AtomicBool, Ordering};

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

pub const LABEL: &str = "dock";
const WIDTH: f64 = 600.0;
const HEIGHT: f64 = 60.0;
/// Room under the pill, so it floats above the screen's edge.
const BOTTOM: f64 = 6.0;

/// Whether Ultimate Notch turned the taskbar's auto-hide on.
static HID_TASKBAR: AtomicBool = AtomicBool::new(false);

/// Turns the Dock on or off, and the taskbar's auto-hide with it.
#[tauri::command]
pub fn dock_set(app: AppHandle, on: bool, hide_taskbar: bool) -> Result<(), String> {
    if !on {
        if let Some(w) = app.get_webview_window(LABEL) {
            let _ = w.destroy();
        }
        restore_taskbar();
        return Ok(());
    }
    if hide_taskbar && !crate::platform::taskbar_autohide() {
        crate::platform::set_taskbar_autohide(true);
        HID_TASKBAR.store(true, Ordering::Relaxed);
    } else if !hide_taskbar {
        restore_taskbar();
    }
    let monitor = app
        .primary_monitor()
        .map_err(|e| e.to_string())?
        .ok_or("no screen")?;
    let scale = monitor.scale_factor();
    // Above Windows' taskbar while it shows; on the screen's edge when it hides.
    let area = monitor.work_area();
    let (pos, size) = if hide_taskbar { (*monitor.position(), *monitor.size()) } else { (area.position, area.size) };
    let x = f64::from(pos.x) + (f64::from(size.width) - WIDTH * scale) / 2.0;
    let y = f64::from(pos.y) + f64::from(size.height) - (HEIGHT + BOTTOM) * scale;
    let at = tauri::PhysicalPosition::new(x.round() as i32, y.round() as i32);
    // Already shown: only moved (the taskbar was hidden or shown again).
    if let Some(window) = app.get_webview_window(LABEL) {
        return window.set_position(at).map_err(|e| e.to_string());
    }
    let window = WebviewWindowBuilder::new(&app, LABEL, WebviewUrl::App("dock.html".into()))
        .title("Ultimate Notch dock")
        .inner_size(WIDTH, HEIGHT)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(false)
        .visible(false)
        .build()
        .map_err(|e| e.to_string())?;
    window.set_position(at).map_err(|e| e.to_string())?;
    window.show().map_err(|e| e.to_string())
}

/// Opens Windows' Start menu, as the Windows key does.
#[tauri::command]
pub fn dock_start_menu() {
    crate::platform::open_start_menu();
}

fn restore_taskbar() {
    if HID_TASKBAR.swap(false, Ordering::Relaxed) {
        crate::platform::set_taskbar_autohide(false);
    }
}

/// At start: the Dock as the settings left it.
pub fn restore(app: &AppHandle) {
    let w = crate::settings::get().widgets;
    if w.dock
        && let Err(e) = dock_set(app.clone(), true, w.hide_taskbar)
    {
        log::warn!("could not show the dock: {e}");
    }
}

/// On quit: Windows' taskbar as it was.
pub fn on_exit() {
    restore_taskbar();
}
