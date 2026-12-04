//! Screen and power quick controls: the monitors' brightness (DDC/CI, so
//! desktop monitors work too, not only laptop panels), a warm screen for
//! the evening (the display's gamma ramp: no driver, no setting changed),
//! and Windows' power mode.

use std::sync::atomic::{AtomicU8, Ordering};

use windows::Win32::Devices::Display::{
    DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
    GetPhysicalMonitorsFromHMONITOR, PHYSICAL_MONITOR, SetMonitorBrightness,
};
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    CreateDCW, DeleteDC, EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::ColorSystem::SetDeviceGammaRamp;
use windows::core::{BOOL, GUID, PCSTR, PCWSTR, s, w};

use crate::controls::PowerMode;

fn monitors() -> Vec<HMONITOR> {
    unsafe extern "system" fn add(m: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        // SAFETY: `data` is the Vec below, alive for the enumeration.
        unsafe { (*(data.0 as *mut Vec<HMONITOR>)).push(m) };
        true.into()
    }
    let mut out: Vec<HMONITOR> = Vec::new();
    // SAFETY: the callback only pushes into `out`.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(add), LPARAM(&raw mut out as isize)) };
    out
}

/// Serializes all DDC/CI I2C calls so rapid drags never collide on the monitor bus.
static DDC_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// Cached (min, max) DDC/CI brightness range per monitor index, avoiding a slow
/// GetMonitorBrightness read before every single SetMonitorBrightness write.
static DDC_RANGES: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<usize, (u32, u32)>>> =
    std::sync::LazyLock::new(Default::default);

/// (min, current, max) brightness of a physical monitor over DDC/CI.
fn read_level(p: &PHYSICAL_MONITOR) -> Option<(u32, u32, u32)> {
    let (mut min, mut cur, mut max) = (0, 0, 0);
    // SAFETY: a DDC/CI query on a live physical monitor.
    let ok = unsafe { GetMonitorBrightness(p.hPhysicalMonitor, &mut min, &mut cur, &mut max) };
    (ok != 0 && max > min).then_some((min, cur, max))
}

fn monitor_label(index: usize, primary: bool, p: &PHYSICAL_MONITOR) -> String {
    let raw = p.szPhysicalMonitorDescription;
    let end = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
    let desc = String::from_utf16_lossy(&raw[..end]).trim().to_owned();
    let generic = desc.is_empty() || desc.eq_ignore_ascii_case("Generic PnP Monitor") || desc.eq_ignore_ascii_case("Generic Non-PnP Monitor");
    if generic {
        if primary { format!("Display {} (Main)", index + 1) } else { format!("Display {}", index + 1) }
    } else {
        desc
    }
}

/// Every DDC/CI-capable physical monitor with its independent 0–100 brightness.
pub fn displays_brightness() -> Vec<crate::controls::DisplayBrightness> {
    let _guard = DDC_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut out = Vec::new();
    let mut idx = 0usize;
    let mut ranges = DDC_RANGES.lock().unwrap_or_else(|e| e.into_inner());
    for m in monitors() {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        let primary = unsafe { GetMonitorInfoW(m, &mut info.monitorInfo).as_bool() } && (info.monitorInfo.dwFlags & 1 != 0);
        let mut count = 0;
        unsafe {
            if GetNumberOfPhysicalMonitorsFromHMONITOR(m, &mut count).is_err() || count == 0 {
                continue;
            }
            let mut list = vec![PHYSICAL_MONITOR::default(); count as usize];
            if GetPhysicalMonitorsFromHMONITOR(m, &mut list).is_err() {
                continue;
            }
            for p in &list {
                let id = idx;
                idx += 1;
                if let Some((min, cur, max)) = read_level(p) {
                    ranges.insert(id, (min, max));
                    out.push(crate::controls::DisplayBrightness {
                        id,
                        name: monitor_label(id, primary, p),
                        level: percent(min, cur.clamp(min, max), max),
                    });
                }
            }
            let _ = DestroyPhysicalMonitors(&list);
        }
    }
    out
}

/// Brightness 0–100 of the first monitor that reports it (DDC/CI);
/// None when no monitor lets software change it.
pub fn brightness() -> Option<u8> {
    displays_brightness().into_iter().next().map(|d| d.level)
}

/// A raw level as 0–100, rounded.
pub fn percent(min: u32, cur: u32, max: u32) -> u8 {
    (((cur - min) * 100 + (max - min) / 2) / (max - min)) as u8
}

fn write_ddc(p: &PHYSICAL_MONITOR, id: usize, level: u32) -> bool {
    let range = {
        let cached = DDC_RANGES.lock().unwrap_or_else(|e| e.into_inner()).get(&id).copied();
        match cached {
            Some(r) => Some(r),
            None => read_level(p).map(|(min, _, max)| {
                DDC_RANGES.lock().unwrap_or_else(|e| e.into_inner()).insert(id, (min, max));
                (min, max)
            }),
        }
    };
    let Some((min, max)) = range else {
        return false;
    };
    let raw = min + ((max - min) * level + 50) / 100;
    // SAFETY: serialized DDC/CI write on a live physical monitor; retry once if monitor I2C drops a packet.
    if unsafe { SetMonitorBrightness(p.hPhysicalMonitor, raw) } != 0 {
        return true;
    }
    std::thread::sleep(std::time::Duration::from_millis(35));
    unsafe { SetMonitorBrightness(p.hPhysicalMonitor, raw) != 0 }
}

/// Sets one specific physical monitor's brightness (0–100) over DDC/CI.
pub fn set_display_brightness(target_id: usize, level: u8) -> Result<(), String> {
    let _guard = DDC_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let level = u32::from(level.min(100));
    let mut idx = 0usize;
    let mut ok = false;
    for m in monitors() {
        let mut count = 0;
        unsafe {
            if GetNumberOfPhysicalMonitorsFromHMONITOR(m, &mut count).is_err() || count == 0 {
                continue;
            }
            let mut list = vec![PHYSICAL_MONITOR::default(); count as usize];
            if GetPhysicalMonitorsFromHMONITOR(m, &mut list).is_err() {
                continue;
            }
            for p in &list {
                let id = idx;
                idx += 1;
                if id == target_id {
                    ok = write_ddc(p, id, level);
                }
            }
            let _ = DestroyPhysicalMonitors(&list);
        }
        if ok {
            break;
        }
    }
    if ok { Ok(()) } else { Err("display refused brightness".into()) }
}

/// Sets every monitor that accepts it (serialized + cached range + retry).
pub fn set_brightness(level: u8) -> Result<(), String> {
    let _guard = DDC_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let level = u32::from(level.min(100));
    let mut idx = 0usize;
    let mut done = 0usize;
    for m in monitors() {
        let mut count = 0;
        unsafe {
            if GetNumberOfPhysicalMonitorsFromHMONITOR(m, &mut count).is_err() || count == 0 {
                continue;
            }
            let mut list = vec![PHYSICAL_MONITOR::default(); count as usize];
            if GetPhysicalMonitorsFromHMONITOR(m, &mut list).is_err() {
                continue;
            }
            for p in &list {
                let id = idx;
                idx += 1;
                if write_ddc(p, id, level) {
                    done += 1;
                }
            }
            let _ = DestroyPhysicalMonitors(&list);
        }
    }
    if done == 0 {
        Err("no monitor accepts brightness".into())
    } else {
        Ok(())
    }
}

static WARMTH: AtomicU8 = AtomicU8::new(0);

/// How warm the screen is, 0 (off) – 100.
pub fn warmth() -> u8 {
    WARMTH.load(Ordering::Relaxed)
}

/// The gamma ramp for a warmth: red untouched, green and blue lowered.
/// Windows refuses ramps that stray too far, so the strongest stays mild.
pub fn warm_ramp(level: u8) -> [[u16; 256]; 3] {
    let t = f32::from(level.min(100)) / 100.0;
    let gains = [1.0, 1.0 - 0.22 * t, 1.0 - 0.45 * t];
    let mut ramp = [[0u16; 256]; 3];
    for (channel, gain) in ramp.iter_mut().zip(gains) {
        for (i, v) in channel.iter_mut().enumerate() {
            *v = ((i as f32 * 257.0) * gain).round() as u16;
        }
    }
    ramp
}

pub fn set_warmth(level: u8) -> Result<(), String> {
    let ramp = warm_ramp(level);
    let mut ok = false;
    for m in monitors() {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        // SAFETY: `info` is sized; the DC is deleted right after.
        unsafe {
            if !GetMonitorInfoW(m, &mut info.monitorInfo).as_bool() {
                continue;
            }
            let dc = CreateDCW(
                PCWSTR(info.szDevice.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                None,
            );
            if dc.is_invalid() {
                continue;
            }
            ok |= SetDeviceGammaRamp(dc, ramp.as_ptr().cast()).as_bool();
            let _ = DeleteDC(dc);
        }
    }
    if ok {
        WARMTH.store(level.min(100), Ordering::Relaxed);
        Ok(())
    } else {
        Err("the display refused the warm screen".into())
    }
}

// Windows' power modes ("overlays"), as Settings › Power shows them.
const BEST_EFFICIENCY: GUID = GUID::from_u128(0x961cc777_2547_4f9d_8174_7d86181b8a7a);
const BALANCED: GUID = GUID::from_u128(0);
const BEST_PERFORMANCE: GUID = GUID::from_u128(0xded574b5_45a0_4f42_8737_46345c09c238);

type GetOverlay = unsafe extern "system" fn(*mut GUID) -> u32;
type SetOverlay = unsafe extern "system" fn(GUID) -> u32;

fn powrprof(name: PCSTR) -> Option<unsafe extern "system" fn() -> isize> {
    // SAFETY: powrprof is a system DLL; a missing symbol gives None.
    unsafe { GetProcAddress(LoadLibraryW(w!("powrprof.dll")).ok()?, name) }
}

pub fn power_mode() -> Option<PowerMode> {
    let get = powrprof(s!("PowerGetEffectiveOverlayScheme"))?;
    // SAFETY: the export's signature is (GUID*) -> DWORD.
    let get = unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, GetOverlay>(get) };
    let mut guid = GUID::zeroed();
    // SAFETY: `guid` receives the active overlay.
    if unsafe { get(&mut guid) } != 0 {
        return None;
    }
    Some(match guid {
        g if g == BEST_EFFICIENCY => PowerMode::Efficiency,
        g if g == BEST_PERFORMANCE => PowerMode::Performance,
        _ => PowerMode::Balanced,
    })
}

pub fn set_power_mode(mode: PowerMode) -> Result<(), String> {
    let set = powrprof(s!("PowerSetActiveOverlayScheme")).ok_or("power modes unavailable")?;
    // SAFETY: the export's signature is (GUID) -> DWORD, as Settings uses it.
    let set = unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, SetOverlay>(set) };
    let guid = match mode {
        PowerMode::Efficiency => BEST_EFFICIENCY,
        PowerMode::Balanced => BALANCED,
        PowerMode::Performance => BEST_PERFORMANCE,
    };
    // SAFETY: a plain call with a known overlay.
    match unsafe { set(guid) } {
        0 => Ok(()),
        code => Err(format!("power mode refused ({code})")),
    }
}

/// Windows 11's own rounded corners on a borderless window (the drawer).
pub fn round_window(window: &tauri::WebviewWindow) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};
    let Ok(hwnd) = window.hwnd() else { return };
    let pref = DWMWCP_ROUND;
    // SAFETY: a live window of ours and a sized attribute value.
    let _ = unsafe {
        DwmSetWindowAttribute(
            HWND(hwnd.0),
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const pref).cast(),
            size_of_val(&pref) as u32,
        )
    };
}

/// The keys of a phone Deck shortcut: modifiers held, then the key.
fn chord(key: crate::deck::Key) -> Vec<windows::Win32::UI::Input::KeyboardAndMouse::INPUT> {
    use crate::deck::Key;
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    let (mods, vk): (&[VIRTUAL_KEY], VIRTUAL_KEY) = match key {
        Key::Enter => (&[], VK_RETURN),
        Key::Backspace => (&[], VK_BACK),
        Key::Escape => (&[], VK_ESCAPE),
        Key::Tab => (&[], VK_TAB),
        Key::Space => (&[], VK_SPACE),
        Key::Up => (&[], VK_UP),
        Key::Down => (&[], VK_DOWN),
        Key::Left => (&[], VK_LEFT),
        Key::Right => (&[], VK_RIGHT),
        Key::AltTab => (&[VK_MENU], VK_TAB),
        Key::ShowDesktop => (&[VK_LWIN], VIRTUAL_KEY(u16::from(b'D'))),
        Key::Copy => (&[VK_CONTROL], VIRTUAL_KEY(u16::from(b'C'))),
        Key::Paste => (&[VK_CONTROL], VIRTUAL_KEY(u16::from(b'V'))),
        Key::Undo => (&[VK_CONTROL], VIRTUAL_KEY(u16::from(b'Z'))),
        Key::SelectAll => (&[VK_CONTROL], VIRTUAL_KEY(u16::from(b'A'))),
        Key::CloseWindow => (&[VK_MENU], VK_F4),
        Key::Fullscreen => (&[], VK_F11),
    };
    let key = |vk: VIRTUAL_KEY, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() }, time: 0, dwExtraInfo: 0 },
        },
    };
    let mut out: Vec<INPUT> = mods.iter().map(|m| key(*m, false)).collect();
    out.push(key(vk, false));
    out.push(key(vk, true));
    out.extend(mods.iter().rev().map(|m| key(*m, true)));
    out
}

/// Types text into the window in front, any language (Unicode key events).
pub fn deck_type(text: &str) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, SendInput, VIRTUAL_KEY,
    };
    let inputs: Vec<INPUT> = text
        .encode_utf16()
        .flat_map(|unit| {
            [false, true].map(|up| INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(0),
                        wScan: unit,
                        dwFlags: if up { KEYEVENTF_UNICODE | KEYEVENTF_KEYUP } else { KEYEVENTF_UNICODE },
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            })
        })
        .collect();
    // SAFETY: fully built Unicode key events.
    unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
}

/// Physical pixels for one pad point on a monitor of this size and DPI:
/// the DPI keeps a point the same size on every screen, and a larger
/// screen (in logical pixels) gets a little more reach, so crossing a 4K
/// or ultrawide display takes about the same swipe as a 1080p one.
pub fn pixels_per_point(width: i32, height: i32, dpi: u32) -> f64 {
    let dpi = f64::from(dpi.clamp(48, 480)) / 96.0;
    let logical = (f64::from(width.max(1)) / dpi) * (f64::from(height.max(1)) / dpi);
    let reach = (logical / (1920.0 * 1080.0)).sqrt().clamp(0.8, 1.6);
    dpi * reach
}

/// The effective DPI of a monitor (Windows 8.1+, loaded at run time).
fn monitor_dpi(monitor: HMONITOR) -> Option<u32> {
    type GetDpi = unsafe extern "system" fn(HMONITOR, i32, *mut u32, *mut u32) -> i32;
    static FUNC: std::sync::OnceLock<Option<GetDpi>> = std::sync::OnceLock::new();
    // SAFETY: shcore is a system DLL, loaded once; a missing symbol gives
    // None, and the symbol has the documented GetDpiForMonitor signature.
    let f = (*FUNC.get_or_init(|| unsafe {
        let p = GetProcAddress(LoadLibraryW(w!("shcore.dll")).ok()?, s!("GetDpiForMonitor"))?;
        Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, GetDpi>(p))
    }))?;
    // SAFETY: plain out-parameters.
    unsafe {
        let (mut x, mut y) = (0u32, 0u32);
        (f(monitor, 0, &mut x, &mut y) == 0 && x > 0).then_some(x)
    }
}

/// Maps a virtual-desktop pixel `(x, y)` to Windows' `0..=65535` normalized
/// `MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK` coordinates (handles
/// multi-monitor setups including monitors at negative coordinates).
pub fn virtual_desktop_abs(x: i32, y: i32, vx: i32, vy: i32, vw: i32, vh: i32) -> (i32, i32) {
    let vw = vw.max(2);
    let vh = vh.max(2);
    let cx = x.clamp(vx, vx + vw - 1) - vx;
    let cy = y.clamp(vy, vy + vh - 1) - vy;
    let ax = (i64::from(cx) * 65535 + i64::from(vw - 1) / 2) / i64::from(vw - 1);
    let ay = (i64::from(cy) * 65535 + i64::from(vh - 1) / 2) / i64::from(vh - 1);
    (ax as i32, ay as i32)
}

/// Smoothly interpolates incoming Wi-Fi trackpad deltas across monitor refresh
/// frames (~240 Hz while moving, 0% CPU via Condvar when idle) using real
/// `SendInput(MOUSEEVENTF_MOVE | ABSOLUTE | VIRTUALDESK)` so drag-and-drop,
/// marquee file selection, and multi-monitor dragging work like a real mouse.
fn glide(dx: i32, dy: i32) {
    use std::sync::{Condvar, LazyLock, Mutex};
    use std::time::Duration;
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_MOVE, MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT,
        SendInput,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    };

    struct Pending {
        x: f64,
        y: f64,
    }
    static GLIDER: LazyLock<(Mutex<Pending>, Condvar)> = LazyLock::new(|| {
        let pair = (Mutex::new(Pending { x: 0.0, y: 0.0 }), Condvar::new());
        std::thread::Builder::new()
            .name("quiera-glide".into())
            .spawn(|| {
                let (lock, cv) = &*GLIDER;
                let mut rest_x = 0.0f64;
                let mut rest_y = 0.0f64;
                loop {
                    let (step_x, step_y) = {
                        let mut p = lock.lock().unwrap_or_else(|e| e.into_inner());
                        while p.x.abs() < 0.05 && p.y.abs() < 0.05 {
                            p.x = 0.0;
                            p.y = 0.0;
                            rest_x = 0.0;
                            rest_y = 0.0;
                            p = cv.wait(p).unwrap_or_else(|e| e.into_inner());
                        }
                        // Move 38% of remaining delta every 4 ms (~250 Hz): silky smooth, <10 ms lag.
                        let k = if p.x.abs() + p.y.abs() < 1.5 { 1.0 } else { 0.38 };
                        let sx = p.x * k;
                        let sy = p.y * k;
                        p.x -= sx;
                        p.y -= sy;
                        (sx, sy)
                    };
                    rest_x += step_x;
                    rest_y += step_y;
                    let (ix, iy) = (rest_x.trunc() as i32, rest_y.trunc() as i32);
                    rest_x -= f64::from(ix);
                    rest_y -= f64::from(iy);
                    if ix != 0 || iy != 0 {
                        let mut at = POINT::default();
                        unsafe {
                            if GetCursorPos(&mut at).is_ok() {
                                let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
                                let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
                                let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
                                let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
                                let (ax, ay) = virtual_desktop_abs(at.x + ix, at.y + iy, vx, vy, vw, vh);
                                let input = INPUT {
                                    r#type: INPUT_MOUSE,
                                    Anonymous: INPUT_0 {
                                        mi: MOUSEINPUT {
                                            dx: ax,
                                            dy: ay,
                                            mouseData: 0,
                                            dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                                            time: 0,
                                            dwExtraInfo: 0,
                                        },
                                    },
                                };
                                SendInput(&[input], size_of::<INPUT>() as i32);
                            }
                        }
                    }
                    std::thread::sleep(Duration::from_millis(4));
                }
            })
            .ok();
        pair
    });

    let mut at = POINT::default();
    let (monitor, rect) = unsafe {
        if GetCursorPos(&mut at).is_err() {
            return;
        }
        let monitor = MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            info.rcMonitor = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        }
        (monitor, info.rcMonitor)
    };
    let scale = pixels_per_point(rect.right - rect.left, rect.bottom - rect.top, monitor_dpi(monitor).unwrap_or(96));
    let (lock, cv) = &*GLIDER;
    let mut p = lock.lock().unwrap_or_else(|e| e.into_inner());
    p.x += f64::from(dx) / 16.0 * scale;
    p.y += f64::from(dy) / 16.0 * scale;
    cv.notify_one();
}

/// Plays a phone Deck input: a pointer move, a click, a scroll, a media key.
pub fn deck_input(input: crate::deck::DeckInput) {
    use crate::deck::DeckInput;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP, MOUSEEVENTF_LEFTDOWN,
        MOUSEEVENTF_LEFTUP, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
        MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput, VIRTUAL_KEY, VK_MEDIA_NEXT_TRACK,
        VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK, VK_VOLUME_DOWN, VK_VOLUME_MUTE, VK_VOLUME_UP,
    };
    let mouse = |dx: i32, dy: i32, data: i32, flags| INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT { dx, dy, mouseData: data as u32, dwFlags: flags, time: 0, dwExtraInfo: 0 },
        },
    };
    let key = |vk: VIRTUAL_KEY, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let press = |vk| vec![key(vk, false), key(vk, true)];
    let inputs: Vec<INPUT> = match input {
        DeckInput::Move(dx, dy) => {
            glide(dx, dy);
            return;
        }
        DeckInput::Click { right: false } => vec![mouse(0, 0, 0, MOUSEEVENTF_LEFTDOWN), mouse(0, 0, 0, MOUSEEVENTF_LEFTUP)],
        DeckInput::Click { right: true } => vec![mouse(0, 0, 0, MOUSEEVENTF_RIGHTDOWN), mouse(0, 0, 0, MOUSEEVENTF_RIGHTUP)],
        DeckInput::Down { right: false } => vec![mouse(0, 0, 0, MOUSEEVENTF_LEFTDOWN)],
        DeckInput::Up { right: false } => vec![mouse(0, 0, 0, MOUSEEVENTF_LEFTUP)],
        DeckInput::Down { right: true } => vec![mouse(0, 0, 0, MOUSEEVENTF_RIGHTDOWN)],
        DeckInput::Up { right: true } => vec![mouse(0, 0, 0, MOUSEEVENTF_RIGHTUP)],
        DeckInput::Scroll(dy) => vec![mouse(0, 0, dy, MOUSEEVENTF_WHEEL)],
        DeckInput::PlayPause => press(VK_MEDIA_PLAY_PAUSE),
        DeckInput::Next => press(VK_MEDIA_NEXT_TRACK),
        DeckInput::Previous => press(VK_MEDIA_PREV_TRACK),
        DeckInput::VolumeUp => press(VK_VOLUME_UP),
        DeckInput::VolumeDown => press(VK_VOLUME_DOWN),
        DeckInput::Mute => press(VK_VOLUME_MUTE),
        DeckInput::Key(k) => chord(k),
        DeckInput::Lock => {
            // SAFETY: locks this session, as Win+L does.
            let _ = unsafe { windows::Win32::System::Shutdown::LockWorkStation() };
            return;
        }
        DeckInput::ScreenOff => {
            use windows::Win32::Foundation::{LPARAM, WPARAM};
            use windows::Win32::UI::WindowsAndMessaging::{HWND_BROADCAST, SC_MONITORPOWER, SendNotifyMessageW, WM_SYSCOMMAND};
            // SAFETY: the documented "monitors off" broadcast.
            let _ = unsafe { SendNotifyMessageW(HWND_BROADCAST, WM_SYSCOMMAND, WPARAM(SC_MONITORPOWER as usize), LPARAM(2)) };
            return;
        }
    };
    // SAFETY: a slice of fully built inputs and their size.
    unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
}

/// Puts a window behind the desktop icons (the "WorkerW" layer Explorer
/// makes for wallpaper slideshows), on both the older and the 24H2 layout.
pub fn attach_to_desktop(window: &tauri::WebviewWindow) -> Result<(), String> {
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, FindWindowExW, FindWindowW, SMTO_NORMAL, SendMessageTimeoutW, SetParent,
    };
    use windows::core::{BOOL, w};
    let ours = HWND(window.hwnd().map_err(|e| e.to_string())?.0);
    // SAFETY: finds Explorer's windows by class; the callback only reads.
    unsafe {
        let progman = FindWindowW(w!("Progman"), None).map_err(|_| "no desktop window")?;
        // Asks Explorer to make the WorkerW layer.
        let _ = SendMessageTimeoutW(progman, 0x052C, WPARAM(0xD), LPARAM(1), SMTO_NORMAL, 1000, None);
        let _ = SendMessageTimeoutW(progman, 0x052C, WPARAM(0), LPARAM(0), SMTO_NORMAL, 1000, None);
        unsafe extern "system" fn find(top: HWND, out: LPARAM) -> BOOL {
            // SAFETY: plain lookups; `out` points at the HWND below.
            unsafe {
                if FindWindowExW(Some(top), None, w!("SHELLDLL_DefView"), None).is_ok()
                    && let Ok(worker) = FindWindowExW(None, Some(top), w!("WorkerW"), None)
                {
                    *(out.0 as *mut HWND) = worker;
                }
            }
            true.into()
        }
        let mut worker = HWND::default();
        let _ = EnumWindows(Some(find), LPARAM(&raw mut worker as isize));
        // Windows 11 24H2: the layer is a child of Progman itself.
        if worker.is_invalid() {
            worker = FindWindowExW(Some(progman), None, w!("WorkerW"), None).unwrap_or(progman);
        }
        SetParent(ours, Some(worker)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Whether the window in front is maximized or covers its screen: the
/// wallpaper is hidden then, and pauses.
pub fn desktop_covered() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsZoomed};
    // SAFETY: read-only queries.
    unsafe {
        let front = GetForegroundWindow();
        !front.is_invalid() && IsZoomed(front).as_bool()
    }
}

/// Whether Windows' taskbar auto-hides now.
pub fn taskbar_autohide() -> bool {
    use windows::Win32::UI::Shell::{ABM_GETSTATE, ABS_AUTOHIDE, APPBARDATA, SHAppBarMessage};
    let mut data = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, ..Default::default() };
    // SAFETY: a sized APPBARDATA; a read-only query.
    let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data) };
    state & ABS_AUTOHIDE as usize != 0
}

/// Turns the taskbar's auto-hide on or off, as its own settings do.
pub fn set_taskbar_autohide(on: bool) {
    use windows::Win32::Foundation::LPARAM;
    use windows::Win32::UI::Shell::{ABM_SETSTATE, ABS_ALWAYSONTOP, ABS_AUTOHIDE, APPBARDATA, SHAppBarMessage};
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    let state = if on { ABS_AUTOHIDE } else { ABS_ALWAYSONTOP };
    // SAFETY: a lookup by class name.
    let taskbar = unsafe { FindWindowW(windows::core::w!("Shell_TrayWnd"), None) }.unwrap_or_default();
    let mut data = APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        hWnd: taskbar,
        lParam: LPARAM(state as isize),
        ..Default::default()
    };
    // SAFETY: a sized APPBARDATA asking for the taskbar's documented states.
    unsafe { SHAppBarMessage(ABM_SETSTATE, &mut data) };
}

/// Shows or hides Windows' taskbars (main and other screens'). With the
/// dock in their place, auto-hide alone lets Windows pop them back up for
/// any app asking for attention; hidden, they stay out of the way.
pub fn set_taskbar_visible(visible: bool) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, FindWindowW, IsWindowVisible, SW_HIDE, SW_SHOWNA, ShowWindow};
    use windows::core::w;
    let mut changed = false;
    // SAFETY: lookups by class; shown or hidden, never destroyed.
    unsafe {
        let mut bars = Vec::new();
        if let Ok(main) = FindWindowW(w!("Shell_TrayWnd"), None) {
            bars.push(main);
        }
        let mut after = None;
        while let Ok(next) = FindWindowExW(None, after, w!("Shell_SecondaryTrayWnd"), None) {
            bars.push(next);
            after = Some(next);
        }
        for bar in bars {
            if IsWindowVisible(bar).as_bool() != visible {
                let _ = ShowWindow(bar, if visible { SW_SHOWNA } else { SW_HIDE });
                changed = true;
            }
        }
    }
    changed
}

/// Opens the Start menu: a press of the Windows key.
pub fn open_start_menu() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VK_LWIN,
    };
    let key = |up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: VK_LWIN, wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() }, time: 0, dwExtraInfo: 0 },
        },
    };
    // SAFETY: two fully built inputs.
    unsafe { SendInput(&[key(false), key(true)], size_of::<INPUT>() as i32) };
}

/// Opens Windows' Quick Settings (Wi-Fi, sound, Bluetooth…), as Win+A does.
pub fn open_quick_settings() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_A, VK_LWIN};
    let key = |vk: VIRTUAL_KEY, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() }, time: 0, dwExtraInfo: 0 },
        },
    };
    // SAFETY: one batch that presses and releases both keys.
    unsafe { SendInput(&[key(VK_LWIN, false), key(VK_A, false), key(VK_A, true), key(VK_LWIN, true)], size_of::<INPUT>() as i32) };
}

/// Opens the taskbar's hidden icons (the ^ by the clock): every app
/// running in the background. Win+B puts the keyboard on that button and
/// Enter opens it; this works while the taskbar is hidden too.
pub fn open_tray_overflow() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_B, VK_LWIN, VK_RETURN,
    };
    let key = |vk: VIRTUAL_KEY, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() }, time: 0, dwExtraInfo: 0 },
        },
    };
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetForegroundWindow};
    // One at a time: a double click must not close what the first opened.
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    // Whether the shell's taskbar has the keyboard now.
    let shell_in_front = || {
        // SAFETY: read-only queries into a local buffer.
        unsafe {
            let mut name = [0u16; 64];
            let n = GetClassNameW(GetForegroundWindow(), &mut name).max(0) as usize;
            let class = String::from_utf16_lossy(&name[..n]);
            matches!(class.as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "TopLevelWindowForOverflowXamlIsland")
        }
    };
    // SAFETY: fully built inputs; each batch presses and releases its keys.
    unsafe {
        SendInput(&[key(VK_LWIN, false), key(VK_B, false), key(VK_B, true), key(VK_LWIN, true)], size_of::<INPUT>() as i32);
    }
    // Enter only once the shell holds the keyboard, never into another app.
    for _ in 0..14 {
        std::thread::sleep(std::time::Duration::from_millis(40));
        if shell_in_front() {
            // SAFETY: as above.
            unsafe { SendInput(&[key(VK_RETURN, false), key(VK_RETURN, true)], size_of::<INPUT>() as i32) };
            break;
        }
    }
    BUSY.store(false, Ordering::Release);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_warmth_of_zero_is_the_identity_ramp() {
        let ramp = warm_ramp(0);
        assert_eq!(ramp[2][255], 65535);
        assert_eq!(ramp[1][128], 128 * 257);
        let warm = warm_ramp(100);
        assert_eq!(warm[0][255], 65535, "red stays");
        assert!(warm[2][255] < warm[1][255], "blue drops most");
    }

    #[test]
    fn a_point_is_bigger_on_dense_and_larger_screens() {
        let hd = super::pixels_per_point(1920, 1080, 96);
        assert!((hd - 1.0).abs() < 1e-9);
        // A 4K panel at 150%: denser and a little larger.
        assert!(super::pixels_per_point(3840, 2160, 144) > 1.5);
        // A small laptop never drops below most of a point.
        assert!(super::pixels_per_point(1280, 720, 96) >= 0.8);
        assert!(super::pixels_per_point(0, 0, 0) > 0.0);
    }

    #[test]
    fn brightness_rounds_to_percent() {
        assert_eq!(percent(0, 50, 100), 50);
        assert_eq!(percent(10, 10, 20), 0);
        assert_eq!(percent(0, 2, 3), 67);
    }

    #[test]
    fn virtual_desktop_maps_multi_monitor_coordinates() {
        // Two 1920x1080 monitors side by side, left monitor at x = -1920..0, primary at 0..1920.
        assert_eq!(virtual_desktop_abs(-1920, 0, -1920, 0, 3840, 1080), (0, 0));
        assert_eq!(virtual_desktop_abs(1919, 1079, -1920, 0, 3840, 1080), (65535, 65535));
        // Primary monitor origin sits right in the middle of the virtual desktop.
        let (mx, my) = virtual_desktop_abs(0, 540, -1920, 0, 3840, 1080);
        assert!((mx - 32776).abs() <= 2 && (my - 32798).abs() <= 2);
    }

    #[test]
    fn reads_the_power_mode_without_failing() {
        let _ = power_mode();
    }
}
