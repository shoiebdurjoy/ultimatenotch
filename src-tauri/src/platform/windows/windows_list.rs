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
    EnumWindows, GW_OWNER, GWL_EXSTYLE, GetForegroundWindow, GetWindow, GetWindowLongPtrW, GetWindowTextLengthW,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, SW_MINIMIZE, SW_RESTORE, SetForegroundWindow,
    ShowWindow, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, PWSTR};

/// An app window: its handle, its program, and whether it is in front.
pub struct AppWindow {
    pub id: isize,
    pub exe: PathBuf,
    pub active: bool,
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

/// Whether Alt+Tab would list this window.
fn listed(hwnd: HWND) -> bool {
    // SAFETY: read-only queries on a window handed by EnumWindows.
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || GetWindowTextLengthW(hwnd) == 0 {
            return false;
        }
        if GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.is_invalid()) {
            return false;
        }
        if GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0 {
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
            if matches!(
                name.as_str(),
                "applicationframehost" | "shellexperiencehost" | "searchhost" | "startmenuexperiencehost" | "textinputhost"
            ) {
                return None;
            }
            Some(AppWindow { id: hwnd.0 as isize, exe, active: hwnd == front })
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
