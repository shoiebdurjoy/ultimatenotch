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
/// Room for many apps, and above the pill for icons as they magnify; only
/// the pill (and that room above it) takes clicks: the window's region.
const WIDTH: f64 = 1200.0;
const HEIGHT: f64 = 320.0;
/// Room under the pill, so it floats above the screen's edge.
const BOTTOM: f64 = 0.0;

/// Whether Ultimate Notch turned the taskbar's auto-hide on.
static HID_TASKBAR: AtomicBool = AtomicBool::new(false);

/// Turns the Dock on or off, and the taskbar's auto-hide with it.
/// Async on purpose: on Windows, building a WebView2 window from a synchronous
/// command deadlocks the WebView2 UI thread.
#[tauri::command]
pub async fn dock_set(app: AppHandle, on: bool, hide_taskbar: bool) -> Result<(), String> {
    apply_dock(app, on, hide_taskbar)
}

pub fn apply_dock(app: AppHandle, on: bool, hide_taskbar: bool) -> Result<(), String> {
    if !on {
        // Hidden, not destroyed: turned on again, it comes straight back.
        if let Some(w) = app.get_webview_window(LABEL) {
            let _ = w.hide();
        }
        restore_taskbar();
        return Ok(());
    }
    if hide_taskbar {
        if !crate::platform::taskbar_autohide() {
            crate::platform::set_taskbar_autohide(true);
            HID_TASKBAR.store(true, Ordering::Relaxed);
        }
        // Auto-hide gives the screen's full height; hiding keeps it away.
        crate::platform::set_taskbar_visible(false);
        watch_taskbar();
    } else {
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
        window.set_position(at).map_err(|e| e.to_string())?;
        return window.show().map_err(|e| e.to_string());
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
    crate::platform::make_layered(&window);
    window.show().map_err(|e| e.to_string())
}

/// Opens Windows' Start menu, as the Windows key does.
#[tauri::command]
pub fn dock_start_menu() {
    crate::platform::open_start_menu();
}

/// Opens the taskbar's hidden icons: the apps running in the background.
/// Off the main thread: it waits a moment between two key presses.
#[tauri::command]
pub async fn dock_tray() {
    crate::platform::open_tray_overflow();
}

/// Opens Windows' Quick Settings: Wi-Fi, sound, Bluetooth and the rest.
#[tauri::command]
pub fn dock_quick_settings() {
    crate::platform::open_quick_settings();
}

/// Turns the Dock on (Windows' taskbar hides) or off (the taskbar is back),
/// saved, from the tray's menu.
pub fn toggle(app: &tauri::AppHandle) {
    let w = crate::settings::get().widgets;
    let on = !w.dock;
    if let Err(e) = crate::settings::update(app, |s| s.widgets.dock = on) {
        log::warn!("could not switch the dock: {e}");
        return;
    }
    let handle = app.clone();
    std::thread::spawn(move || {
        if let Err(e) = apply_dock(handle, on, w.hide_taskbar) {
            log::warn!("could not switch the dock: {e}");
        }
    });
}

/// The programs running now (file names), to find apps running in the
/// background with no window: read only when the Dock's ^ list opens.
#[tauri::command]
pub async fn dock_processes() -> Vec<String> {
    crate::platform::process_names()
}

/// A program or shortcut kept in the Dock by its path (one dropped on it
/// that the Start menu does not list): only these may be opened by path.
fn pinnable(path: &str) -> Option<std::path::PathBuf> {
    let p = std::path::PathBuf::from(path);
    let ext = p.extension()?.to_string_lossy().to_lowercase();
    (matches!(ext.as_str(), "exe" | "lnk" | "url" | "appref-ms") && p.is_absolute() && p.is_file()).then_some(p)
}

/// The icon of a program kept by its path.
#[tauri::command]
pub fn dock_path_icon(path: String) -> Result<String, String> {
    let p = pinnable(&path).ok_or("not a program")?;
    Ok(crate::controls::app_icon_url(&p, 0).0)
}

/// Opens a program kept by its path, as a double-click on it would.
#[tauri::command]
pub fn dock_open_path(path: String) -> Result<(), String> {
    // Only a program the Dock keeps: nothing else may be opened by path.
    if !crate::settings::get().widgets.dock_apps.iter().any(|a| a == &path) {
        return Err("not in the Dock".into());
    }
    let p = pinnable(&path).ok_or("not a program")?;
    std::process::Command::new("explorer.exe").arg(p).spawn().map(|_| ()).map_err(|e| e.to_string())
}

fn restore_taskbar() {
    if HID_TASKBAR.swap(false, Ordering::Relaxed) {
        crate::platform::set_taskbar_autohide(false);
    }
    crate::platform::set_taskbar_visible(true);
}

/// Keeps the taskbar hidden while the dock replaces it: Windows shows it
/// again after a sleep or an Explorer restart. One cheap check every 3 s,
/// and only while the option is on.
fn watch_taskbar() {
    static WATCHING: AtomicBool = AtomicBool::new(false);
    if WATCHING.swap(true, Ordering::Relaxed) {
        return;
    }
    std::thread::spawn(|| {
        loop {
            std::thread::sleep(std::time::Duration::from_secs(3));
            let w = crate::settings::get().widgets;
            if !(w.dock && w.hide_taskbar) {
                WATCHING.store(false, Ordering::Relaxed);
                return;
            }
            crate::platform::set_taskbar_visible(false);
        }
    });
}

/// At start: the Dock as the settings left it.
pub fn restore(app: &AppHandle) {
    let w = crate::settings::get().widgets;
    if w.dock
        && let Err(e) = apply_dock(app.clone(), true, w.hide_taskbar)
    {
        log::warn!("could not show the dock: {e}");
    }
}

/// On quit: Windows' taskbar as it was.
pub fn on_exit() {
    restore_taskbar();
}

/// Mirrors `DockWindow` in `src/dock/Dock.tsx`.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DockWindow {
    pub id: i64,
    /// The program's name ("chrome"), to match it with a pinned app.
    pub exe: String,
    /// Stable per program: windows of one app share it.
    pub app: String,
    pub icon: String,
    pub title: String,
    pub active: bool,
}

/// The app windows open now (as Alt+Tab lists them).
#[tauri::command]
pub async fn dock_windows() -> Vec<DockWindow> {
    crate::platform::app_windows()
        .into_iter()
        .map(|w| {
            let (icon, app) = crate::controls::app_icon_url(&w.exe, w.id);
            DockWindow {
                id: w.id as i64,
                exe: w.exe.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default(),
                app,
                icon,
                title: w.title,
                active: w.active,
            }
        })
        .collect()
}

/// Whether any visible app window currently overlaps the Dock's bottom strip.
#[tauri::command]
pub fn dock_overlapped() -> bool {
    crate::platform::dock_overlapped()
}

/// Brings a window forward, or minimizes it when it is in front.
#[tauri::command]
pub fn dock_focus(id: i64) -> Result<(), String> {
    crate::platform::focus_or_minimize(id as isize)
}

/// Asks a window to close cleanly (`WM_CLOSE`), like the taskbar preview's X.
#[tauri::command]
pub fn dock_close_window(id: i64) {
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{IsWindow, PostMessageW, WM_CLOSE};
        let hwnd = HWND(id as isize as *mut c_void);
        unsafe {
            if IsWindow(Some(hwnd)).as_bool() {
                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
    #[cfg(not(windows))]
    let _ = id;
}

/// Minimizes a window directly from the Dock's menu.
#[tauri::command]
pub fn dock_minimize_window(id: i64) {
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{IsWindow, SW_MINIMIZE, ShowWindow};
        let hwnd = HWND(id as isize as *mut c_void);
        unsafe {
            if IsWindow(Some(hwnd)).as_bool() {
                let _ = ShowWindow(hwnd, SW_MINIMIZE);
            }
        }
    }
    #[cfg(not(windows))]
    let _ = id;
}

/// Toggles Show Desktop (Win+D), like Windows taskbar's far-right sliver.
#[tauri::command]
pub fn dock_show_desktop() {
    crate::platform::deck_input(crate::deck::DeckInput::Key(crate::deck::Key::ShowDesktop));
}

/// Nudges master volume up or down (scroll wheel over the Dock's sound icon).
#[tauri::command]
pub fn dock_volume_step(delta: i8) {
    let controls = crate::platform::read_controls();
    if let Some((level, _)) = controls.master {
        let next = (level as i16 + delta as i16).clamp(0, 100) as u8;
        let _ = crate::platform::set_master_volume(next);
    }
}

/// Toggles master mute (right-click on the Dock's sound icon).
#[tauri::command]
pub fn dock_toggle_mute() {
    let controls = crate::platform::read_controls();
    if let Some((_, muted)) = controls.master {
        let _ = crate::platform::set_master_mute(!muted);
    }
}

/// Only the pill takes clicks, and the window list above it while open:
/// rectangles in CSS pixels of the dock's window.
#[tauri::command]
pub fn dock_region(window: tauri::WebviewWindow, rects: Vec<[f64; 5]>) {
    let scale = window.scale_factor().unwrap_or(1.0);
    let px = |v: f64| (v * scale).round() as i32;
    let rects: Vec<_> = rects
        .iter()
        .take(4)
        .map(|[x, y, w, h, r]| (crate::island::geometry::PhysRect { x: px(*x), y: px(*y), width: px(*w), height: px(*h) }, px(*r)))
        .collect();
    crate::platform::set_rounded_region(&window, &rects);
}
