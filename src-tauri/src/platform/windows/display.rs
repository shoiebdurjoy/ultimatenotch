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

/// Runs `f` on each physical monitor, then releases them.
fn each_physical<T>(mut f: impl FnMut(&PHYSICAL_MONITOR) -> Option<T>) -> Vec<T> {
    let mut out = Vec::new();
    for m in monitors() {
        let mut count = 0;
        // SAFETY: plain queries; the handles are destroyed below.
        unsafe {
            if GetNumberOfPhysicalMonitorsFromHMONITOR(m, &mut count).is_err() || count == 0 {
                continue;
            }
            let mut list = vec![PHYSICAL_MONITOR::default(); count as usize];
            if GetPhysicalMonitorsFromHMONITOR(m, &mut list).is_err() {
                continue;
            }
            out.extend(list.iter().filter_map(&mut f));
            let _ = DestroyPhysicalMonitors(&list);
        }
    }
    out
}

/// (min, current, max) brightness of a physical monitor over DDC/CI.
fn read_level(p: &PHYSICAL_MONITOR) -> Option<(u32, u32, u32)> {
    let (mut min, mut cur, mut max) = (0, 0, 0);
    // SAFETY: a DDC/CI query on a live physical monitor.
    let ok = unsafe { GetMonitorBrightness(p.hPhysicalMonitor, &mut min, &mut cur, &mut max) };
    (ok != 0 && max > min).then_some((min, cur, max))
}

/// Brightness 0–100 of the first monitor that reports it (DDC/CI);
/// None when no monitor lets software change it.
pub fn brightness() -> Option<u8> {
    each_physical(|p| {
        read_level(p).map(|(min, cur, max)| percent(min, cur.clamp(min, max), max))
    })
    .into_iter()
    .next()
}

/// A raw level as 0–100, rounded.
pub fn percent(min: u32, cur: u32, max: u32) -> u8 {
    (((cur - min) * 100 + (max - min) / 2) / (max - min)) as u8
}

/// Sets every monitor that accepts it. DDC/CI is slow (tens of ms per
/// monitor), so the command runs off the main thread.
pub fn set_brightness(level: u8) -> Result<(), String> {
    let level = u32::from(level.min(100));
    let done = each_physical(|p| {
        let (min, _, max) = read_level(p)?;
        // SAFETY: a DDC/CI call on a live physical monitor.
        (unsafe { SetMonitorBrightness(p.hPhysicalMonitor, min + (max - min) * level / 100) } != 0)
            .then_some(())
    });
    if done.is_empty() {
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
    fn brightness_rounds_to_percent() {
        assert_eq!(percent(0, 50, 100), 50);
        assert_eq!(percent(10, 10, 20), 0);
        assert_eq!(percent(0, 2, 3), 67);
    }

    #[test]
    fn reads_the_power_mode_without_failing() {
        let _ = power_mode();
    }
}
