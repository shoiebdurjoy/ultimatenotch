//! The app windows the Dock shows, as Alt+Tab lists them: visible,
//! unowned, not tool windows, not cloaked (other desktops, suspended Store
//! apps), with a title. And bringing one forward, or minimizing it when it
//! is already in front, as a Mac dock does.

use std::ffi::c_void;
use std::path::PathBuf;

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GWL_EXSTYLE, GetForegroundWindow, GetWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowTextLengthW, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, SW_MINIMIZE, SW_RESTORE,
    SetForegroundWindow, ShowWindow, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, PWSTR};

/// An app window: its handle, its program, and whether it is in front.
pub struct AppWindow {
    pub id: isize,
    pub exe: PathBuf,
    pub title: String,
    pub active: bool,
}

fn title_of(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    // SAFETY: a live window; the buffer's size is passed.
    let n = unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowTextW(hwnd, &mut buf) }.max(0) as usize;
    String::from_utf16_lossy(&buf[..n])
}

fn exe_of(pid: u32) -> Option<PathBuf> {
    // SAFETY: a query-only handle, closed before returning.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut path = [0u16; 520];
        let mut len = path.len() as u32;
        let read = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut len);
        let _ = CloseHandle(process);
        read.ok()?;
        Some(PathBuf::from(String::from_utf16_lossy(&path[..len as usize])))
    }
}

/// Windows shell & system helper processes that should never appear as Dock apps.
fn is_system_helper(name: &str) -> bool {
    matches!(
        name,
        "applicationframehost"
            | "shellexperiencehost"
            | "shellhost"
            | "searchhost"
            | "startmenuexperiencehost"
            | "textinputhost"
            | "openwith"
            | "conhost"
            | "openconsole"
            | "lockapp"
            | "pickerhost"
            | "credentialuibroker"
            | "runtimebroker"
            | "widgets"
            | "phoneexperiencehost"
    )
}

/// Whether Alt+Tab / the taskbar would list this window.
fn listed(hwnd: HWND) -> bool {
    use windows::Win32::Foundation::RECT;
    // SAFETY: read-only queries on a window handed by EnumWindows.
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || GetWindowTextLengthW(hwnd) == 0 {
            return false;
        }
        if GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.is_invalid()) {
            return false;
        }
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if ex & WS_EX_TOOLWINDOW.0 != 0 {
            return false;
        }
        if ex & WS_EX_NOACTIVATE.0 != 0 && ex & WS_EX_APPWINDOW.0 == 0 {
            return false;
        }
        let mut r = RECT::default();
        if !IsIconic(hwnd).as_bool() && GetWindowRect(hwnd, &mut r).is_ok() && (r.right <= r.left || r.bottom <= r.top) {
            return false;
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&raw mut cloaked).cast(), size_of::<u32>() as u32);
        cloaked == 0
    }
}

/// The app windows open now, front to back.
pub fn app_windows() -> Vec<AppWindow> {
    unsafe extern "system" fn add(hwnd: HWND, out: LPARAM) -> BOOL {
        // SAFETY: `out` is the Vec below, alive for the enumeration.
        let list = unsafe { &mut *(out.0 as *mut Vec<HWND>) };
        if listed(hwnd) {
            list.push(hwnd);
        }
        true.into()
    }
    let mut handles: Vec<HWND> = Vec::new();
    // SAFETY: the callback only reads and pushes into `handles`.
    let _ = unsafe { EnumWindows(Some(add), LPARAM(&raw mut handles as isize)) };
    // SAFETY: plain queries.
    let (front, own) = unsafe { (GetForegroundWindow(), GetCurrentProcessId()) };
    handles
        .into_iter()
        .filter_map(|hwnd| {
            let mut pid = 0u32;
            // SAFETY: a live window.
            unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
            if pid == own || pid == 0 {
                return None;
            }
            let exe = exe_of(pid)?;
            // The shell's own frames (Start, search…) are not apps.
            let name = exe.file_stem()?.to_string_lossy().to_lowercase();
            if is_system_helper(&name) {
                return None;
            }
            Some(AppWindow { id: hwnd.0 as isize, exe, title: title_of(hwnd), active: hwnd == front })
        })
        .collect()
}

/// Brings a window forward; when it is already in front, minimizes it.
pub fn focus_or_minimize(id: isize) -> Result<(), String> {
    let hwnd = HWND(id as *mut c_void);
    // SAFETY: a handle checked live first; Windows lets the process that
    // got the last click (the Dock's) bring a window forward.
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() {
            return Err("that window is gone".into());
        }
        if GetForegroundWindow() == hwnd && !IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_MINIMIZE);
            return Ok(());
        }
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
    Ok(())
}

/// A window's own icon (what the taskbar shows) as PNG: tries the process's
/// executable icon at full resolution first (sharp at 256 px), falling back
/// to the window's `WM_GETICON` / class icon for Store or custom windows.
pub fn window_icon_png(id: isize, size: u32) -> Option<Vec<u8>> {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC,
        DeleteObject, SelectObject,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        DI_NORMAL, DrawIconEx, GCLP_HICON, GetClassLongPtrW, HICON, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_GETICON,
    };
    let hwnd = HWND(id as *mut c_void);
    // Prefer the executable's high-res shell icon over WM_GETICON (which is often 32×32).
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid != 0
        && let Some(exe) = exe_of(pid)
        && let Some(png) = super::file_thumbnail(&exe, size.max(256))
    {
        return Some(png);
    }
    let side = size as i32;
    // SAFETY: icon handles are borrowed from the window (not freed); the
    // DIB and DC are created and released here.
    unsafe {
        let mut icon = 0usize;
        for kind in [1usize, 2, 0] {
            let mut out = 0usize;
            let _ = SendMessageTimeoutW(hwnd, WM_GETICON, WPARAM(kind), LPARAM(0), SMTO_ABORTIFHUNG, 80, Some(&mut out));
            if out != 0 {
                icon = out;
                break;
            }
        }
        if icon == 0 {
            icon = GetClassLongPtrW(hwnd, GCLP_HICON);
        }
        if icon == 0 {
            return None;
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: side,
                biHeight: -side,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let dc = CreateCompatibleDC(None);
        let mut bits: *mut c_void = std::ptr::null_mut();
        let Ok(dib) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(dc);
            return None;
        };
        let old = SelectObject(dc, dib.into());
        let drawn = DrawIconEx(dc, 0, 0, HICON(icon as *mut c_void), side, side, 0, None, DI_NORMAL).is_ok();
        let n = (side * side) as usize;
        let bgra = std::slice::from_raw_parts(bits as *const u8, n * 4).to_vec();
        SelectObject(dc, old);
        let _ = DeleteObject(dib.into());
        let _ = DeleteDC(dc);
        if !drawn {
            return None;
        }
        let has_alpha = bgra.chunks(4).any(|p| p[3] != 0);
        let mut rgba = Vec::with_capacity(n * 4);
        for p in bgra.chunks(4) {
            let a = if has_alpha { p[3] } else if p[0] | p[1] | p[2] != 0 { 255 } else { 0 };
            // Windows draws premultiplied: undo it.
            let un = |c: u8| if a == 0 { 0 } else { ((u32::from(c) * 255) / u32::from(a)).min(255) as u8 };
            rgba.extend_from_slice(&[un(p[2]), un(p[1]), un(p[0]), a]);
        }
        crate::shelf::encode_png(&crate::shelf::Rgba { width: size, height: size, pixels: rgba })
    }
}

/// Whether any visible, non-minimized app window on the primary monitor
/// currently overlaps the Dock's bottom strip (maximized or dragged down over
/// the bottom edge). Used for Smart Dock auto-hide (Intellihide / Dodge).
pub fn dock_overlapped() -> bool {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
    use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
    let (sw, sh) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    if sw <= 0 || sh <= 0 {
        return false;
    }
    let dock_top = sh - 76;
    let dock_left = sw / 5;
    let dock_right = sw - sw / 5;
    let own = unsafe { GetCurrentProcessId() };
    let mut handles: Vec<HWND> = Vec::new();
    unsafe extern "system" fn add(hwnd: HWND, out: LPARAM) -> BOOL {
        let list = unsafe { &mut *(out.0 as *mut Vec<HWND>) };
        if listed(hwnd) {
            list.push(hwnd);
        }
        true.into()
    }
    let _ = unsafe { EnumWindows(Some(add), LPARAM(&raw mut handles as isize)) };
    for hwnd in handles {
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid == 0 || pid == own {
            continue;
        }
        if unsafe { IsIconic(hwnd).as_bool() } {
            continue;
        }
        // Progman is the Desktop itself: EnumWindows is top-to-bottom in Z-order,
        // so anything below Progman (e.g. after Win+D Show Desktop) is behind the Desktop.
        let mut cls = [0u16; 64];
        let clen = unsafe { GetClassNameW(hwnd, &mut cls) }.max(0) as usize;
        let class_name = String::from_utf16_lossy(&cls[..clen]);
        if class_name == "Progman" {
            break;
        }
        if matches!(
            class_name.as_str(),
            "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "Windows.UI.Core.CoreWindow"
        ) {
            continue;
        }
        if let Some(exe) = exe_of(pid) {
            let name = exe.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
            if is_system_helper(&name) {
                continue;
            }
        }
        let mut r = RECT::default();
        let ok = unsafe {
            DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), size_of::<RECT>() as u32).is_ok()
                || GetWindowRect(hwnd, &mut r).is_ok()
        };
        if !ok {
            continue;
        }
        // Only windows overlapping the primary monitor's bottom Dock zone.
        if r.right > dock_left && r.left < dock_right && r.bottom > dock_top && r.top < sh {
            return true;
        }
    }
    false
}
