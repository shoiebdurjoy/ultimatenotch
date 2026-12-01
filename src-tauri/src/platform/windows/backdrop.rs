//! Liquid glass: a small window of its own, just under the island, that
//! Windows fills with acrylic (the blur the Start menu uses). It is not
//! layered, so its region clips the blur exactly: the island's transparent
//! window could not, its blur spilled over the whole window. The interface
//! sends the island's shape as it animates, and the backdrop follows it.
//! It never takes clicks or the keyboard.

use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetWindowRect, RegisterClassW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE,
    SetWindowPos, ShowWindow, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{s, w};

static BACKDROPS: [AtomicIsize; 2] = [AtomicIsize::new(0), AtomicIsize::new(0)];

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: the default handling for a window that draws nothing itself.
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

/// Acrylic on a window, tinted dark enough for white text on any wallpaper.
pub fn acrylic(hwnd: HWND, on: bool) {
    #[repr(C)]
    struct Accent {
        state: u32,
        flags: u32,
        color: u32,
        animation: u32,
    }
    #[repr(C)]
    struct Data {
        attribute: u32,
        data: *mut c_void,
        size: usize,
    }
    type SetComposition = unsafe extern "system" fn(HWND, *mut Data) -> i32;
    // SAFETY: user32's export, checked for presence; layout as the shell uses it.
    unsafe {
        let Ok(user32) = GetModuleHandleW(w!("user32.dll")) else { return };
        let Some(f) = GetProcAddress(user32, s!("SetWindowCompositionAttribute")) else { return };
        let set: SetComposition = std::mem::transmute(f);
        let mut accent = Accent { state: if on { 4 } else { 0 }, flags: 0, color: 0x2218_1614, animation: 0 };
        let mut data = Data { attribute: 19, data: (&raw mut accent).cast(), size: size_of::<Accent>() };
        set(hwnd, &mut data);
    }
}

fn backdrop(slot: usize) -> Option<HWND> {
    let raw = BACKDROPS[slot].load(Ordering::Relaxed);
    if raw != 0 {
        return Some(HWND(raw as *mut c_void));
    }
    // SAFETY: a plain popup of our own class; it lives as long as the app.
    unsafe {
        let instance = GetModuleHandleW(None).ok()?;
        let class = w!("UltimateNotchBackdrop");
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance.into(), lpszClassName: class, ..Default::default() };
        // Registered once; a second call just fails, harmlessly.
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_TOPMOST,
            class,
            w!("Ultimate Notch glass"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .ok()?;
        acrylic(hwnd, true);
        BACKDROPS[slot].store(hwnd.0 as isize, Ordering::Relaxed);
        Some(hwnd)
    }
}

/// Puts the glass under the island's shape: `x, y, width, height` in the
/// island window's physical pixels, `radius` its lower corners. A zero
/// size hides it.
#[allow(clippy::too_many_arguments)]
pub fn place_backdrop(slot: usize, island: HWND, x: i32, y: i32, width: i32, height: i32, radius: i32, round_top: bool) {
    let Some(hwnd) = backdrop(slot) else { return };
    // SAFETY: windows of this process; regions are handed to the system.
    unsafe {
        if width <= 0 || height <= 0 {
            let _ = ShowWindow(hwnd, SW_HIDE);
            return;
        }
        let mut origin = RECT::default();
        if GetWindowRect(island, &mut origin).is_err() {
            return;
        }
        // Windows ignores a window's region for its blur, but clips the
        // blur to its own rounded corners (Windows 11). So the layer is
        // rounded by Windows and tucked inside the island's edge, where the
        // island's wider curve hides its corners; above the screen's top
        // edge for the island, whose top is square.
        // Windows rounds 8 px; the island curves wider. Along the diagonal
        // the two curves part by (r - 8)(1 - 1/sqrt 2): an inset of about
        // 15% of the island's radius keeps the blur's corner inside its
        // curve, with a band too thin to see.
        let inset = (f64::from(radius) * 0.15).round() as i32;
        let (bx, by, bw, bh) = if round_top {
            (x + inset, y + inset, width - 2 * inset, height - 2 * inset)
        } else {
            (x + inset, y - 12, width - 2 * inset, height + 12 - inset)
        };
        if bw <= 0 || bh <= 0 {
            let _ = ShowWindow(hwnd, SW_HIDE);
            return;
        }
        let pref = windows::Win32::Graphics::Dwm::DWMWCP_ROUND;
        let _ = windows::Win32::Graphics::Dwm::DwmSetWindowAttribute(
            hwnd,
            windows::Win32::Graphics::Dwm::DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const pref).cast(),
            size_of_val(&pref) as u32,
        );
        let (x, y, width, height) = (bx, by, bw, bh);
        // Just under the island in the z-order: above everything else.
        let _ = SetWindowPos(hwnd, Some(island), origin.left + x, origin.top + y, width, height, SWP_NOACTIVATE);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
}

pub fn hide_backdrop(slot: usize) {
    let raw = BACKDROPS[slot].load(Ordering::Relaxed);
    if raw != 0 {
        // SAFETY: our own window.
        let _ = unsafe { ShowWindow(HWND(raw as *mut c_void), SW_HIDE) };
    }
}
