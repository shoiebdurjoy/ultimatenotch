//! Whether someone is at the computer, and whether a call or a recording is
//! on: what the companion needs to time its nudges kindly.

use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, FILETIME};
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Power::{
    ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, KEY_READ, REG_NOTIFY_CHANGE_LAST_SET,
    REG_NOTIFY_CHANGE_NAME, RRF_RT_REG_QWORD, RegCloseKey, RegEnumKeyExW, RegGetValueW,
    RegNotifyChangeKeyValue, RegOpenKeyExW,
};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{
    GetSystemTimes, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
};
use windows::core::BOOL;
use windows::core::{PCWSTR, PWSTR, w};

/// Milliseconds since the last keyboard or mouse input in this session.
pub fn input_idle_ms() -> Option<u64> {
    let mut info = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: `info` is a valid, sized LASTINPUTINFO.
    if !unsafe { GetLastInputInfo(&mut info) }.as_bool() {
        return None;
    }
    // Both are 32-bit tick counts: wrapping subtraction survives the 49.7-day rollover.
    // SAFETY: no arguments.
    let now = unsafe { GetTickCount() };
    Some(u64::from(now.wrapping_sub(info.dwTime)))
}

/// The app in front, or None (the desktop, a locked session).
pub fn foreground_app() -> Option<crate::platform::ForegroundApp> {
    // SAFETY: plain window and process queries; buffers sized as passed,
    // the process handle closed before returning.
    unsafe {
        let window = GetForegroundWindow();
        if window.is_invalid() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(window, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let mut title = [0u16; 256];
        let title_len = GetWindowTextW(window, &mut title).max(0) as usize;
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut path = [0u16; 520];
        let mut len = path.len() as u32;
        let read = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(process);
        read.ok()?;
        let path = String::from_utf16_lossy(&path[..len as usize]);
        let exe = std::path::Path::new(&path)
            .file_stem()?
            .to_string_lossy()
            .into_owned();
        Some(crate::platform::ForegroundApp {
            exe,
            title: String::from_utf16_lossy(&title[..title_len]),
        })
    }
}

/// The titles of the visible top-level windows (looked at, never kept).
pub fn window_titles() -> Vec<String> {
    unsafe extern "system" fn each(window: HWND, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the `Vec` passed below, alive for the whole enumeration.
        let titles = unsafe { &mut *(list.0 as *mut Vec<String>) };
        // SAFETY: plain window queries into a sized buffer.
        unsafe {
            if IsWindowVisible(window).as_bool() {
                let mut buf = [0u16; 256];
                let len = GetWindowTextW(window, &mut buf).max(0) as usize;
                if len > 0 {
                    titles.push(String::from_utf16_lossy(&buf[..len]));
                }
            }
        }
        true.into()
    }
    let mut titles: Vec<String> = Vec::new();
    // SAFETY: the callback only touches `titles`, which outlives the call.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut titles as isize)) };
    titles
}

fn ticks(t: FILETIME) -> u64 {
    (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
}

/// The processor's cumulative (idle, total) times since boot, in 100 ns units.
pub fn cpu_times() -> Option<(u64, u64)> {
    let (mut idle, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: three valid FILETIME out-pointers.
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
    // Kernel time includes idle time.
    Some((ticks(idle), ticks(kernel) + ticks(user)))
}

/// Memory in use, in percent.
pub fn memory_load() -> Option<u32> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `status` is sized and valid.
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    Some(status.dwMemoryLoad)
}

/// Bytes free for this user on the Windows drive.
pub fn system_disk_free() -> Option<u64> {
    let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let root: Vec<u16> = format!("{drive}\\").encode_utf16().chain([0]).collect();
    let mut free = 0u64;
    // SAFETY: `root` is NUL-terminated; `free` receives the count.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(root.as_ptr()), Some(&mut free), None, None) }.ok()?;
    Some(free)
}

/// Keeps the PC and its screen awake while `on`, for the calling thread
/// (Windows drops the request when that thread asks again with `on` false).
pub fn hold_awake(on: bool) {
    let flags = if on {
        ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
    } else {
        ES_CONTINUOUS
    };
    // SAFETY: plain flags, no pointers.
    unsafe { SetThreadExecutionState(flags) };
}

/// Whether any app is using the camera or the microphone right now, as
/// Windows' privacy settings record it: an app in use has a start time and
/// no stop time yet.
pub fn capture_in_use() -> bool {
    let (camera, mic) = capture_kinds();
    camera || mic
}

/// (camera, microphone): each in use right now by some app.
pub fn capture_kinds() -> (bool, bool) {
    let in_use = |path| Key::open(HKEY_CURRENT_USER, path).is_some_and(|key| key.any_in_use(true));
    (
        in_use(w!(
            r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\webcam"
        )),
        in_use(w!(
            r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone"
        )),
    )
}

/// Calls `changed(camera, mic)` each time a call app starts or stops using
/// the camera or the microphone. The thread sleeps until Windows changes
/// the consent store: no polling, nothing to do while nothing happens.
pub fn watch_capture(changed: impl Fn(bool, bool) + Send + 'static) {
    use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForMultipleObjects};
    let spawned = std::thread::Builder::new()
        .name("quiera-capture".into())
        .spawn(move || {
            let base = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\";
            let open = |name: &str| {
                let path = windows::core::HSTRING::from(format!("{base}{name}"));
                let mut key = HKEY::default();
                // SAFETY: a valid path; `key` receives the handle.
                let status = unsafe {
                    RegOpenKeyExW(HKEY_CURRENT_USER, &path, None, KEY_NOTIFY | KEY_READ, &mut key)
                };
                (status == ERROR_SUCCESS).then_some(Key(key))
            };
            let keys: Vec<Key> = ["webcam", "microphone"].into_iter().filter_map(open).collect();
            if keys.is_empty() {
                return;
            }
            // SAFETY: unnamed auto-reset events, owned by this thread.
            let events: Vec<_> = keys
                .iter()
                .filter_map(|_| unsafe { CreateEventW(None, false, false, None) }.ok())
                .collect();
            if events.len() != keys.len() {
                return;
            }
            let arm = |key: &Key, event| {
                // SAFETY: an open key and a live event; asynchronous notice.
                unsafe {
                    RegNotifyChangeKeyValue(
                        key.0,
                        true,
                        REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET,
                        Some(event),
                        true,
                    )
                }
            };
            let mut last = capture_kinds();
            changed(last.0, last.1);
            loop {
                for (key, event) in keys.iter().zip(&events) {
                    let _ = arm(key, *event);
                }
                // SAFETY: waits on events this thread owns.
                unsafe { WaitForMultipleObjects(&events, false, INFINITE) };
                // Apps write start and stop in quick bursts: settle first.
                std::thread::sleep(std::time::Duration::from_millis(250));
                let now = capture_kinds();
                if now != last {
                    last = now;
                    changed(now.0, now.1);
                }
            }
        });
    if let Err(e) = spawned {
        log::warn!("could not watch the camera and microphone: {e}");
    }
}

/// Apps that use the camera or microphone for calls, meetings and recording.
/// Background holders (audio drivers, rundll32, effects) are ignored, so the
/// dot means "you are on a call", as on a phone.
const CALL_APPS: [&str; 16] = [
    "zoom", "teams", "discord", "slack", "skype", "webex", "whatsapp", "telegram", "signal",
    "chrome", "msedge", "firefox", "brave", "opera", "obs64", "meet",
];

/// The registry names an app by its path (`C:#Program Files#Zoom#bin#Zoom.exe`)
/// or its package (`MicrosoftTeams_8wekyb3d8bbwe`).
fn is_call_app(name: &str) -> bool {
    let name = name.to_lowercase();
    let file = name.rsplit('#').next().unwrap_or(&name);
    CALL_APPS.iter().any(|app| file.contains(app))
}

struct Key(HKEY);

impl Key {
    fn open(parent: HKEY, path: PCWSTR) -> Option<Self> {
        let mut key = HKEY::default();
        // SAFETY: `path` is a valid wide string; `key` receives the handle.
        let status = unsafe { RegOpenKeyExW(parent, path, None, KEY_READ, &mut key) };
        (status == ERROR_SUCCESS).then_some(Self(key))
    }

    /// Its subkeys' names, NUL-terminated.
    fn children(&self) -> Vec<Vec<u16>> {
        let mut out = Vec::new();
        for index in 0.. {
            let mut name = [0u16; 512];
            let mut len = name.len() as u32;
            // SAFETY: `name` holds `len` characters.
            let status = unsafe {
                RegEnumKeyExW(
                    self.0,
                    index,
                    Some(PWSTR(name.as_mut_ptr())),
                    &mut len,
                    None,
                    None,
                    None,
                    None,
                )
            };
            if status != ERROR_SUCCESS {
                break;
            }
            let mut owned = name[..len as usize].to_vec();
            owned.push(0);
            out.push(owned);
        }
        out
    }

    fn qword(&self, sub: &[u16], value: PCWSTR) -> Option<u64> {
        let mut data = 0u64;
        let mut size = size_of::<u64>() as u32;
        // SAFETY: `sub` is NUL-terminated; `data` holds `size` bytes.
        let status = unsafe {
            RegGetValueW(
                self.0,
                PCWSTR(sub.as_ptr()),
                value,
                RRF_RT_REG_QWORD,
                None,
                Some((&raw mut data).cast()),
                Some(&mut size),
            )
        };
        (status == ERROR_SUCCESS).then_some(data)
    }

    /// Whether one of its apps (and, one level down, the desktop apps under
    /// "NonPackaged") is in use.
    fn any_in_use(&self, descend: bool) -> bool {
        self.children().iter().any(|child| {
            let start = self.qword(child, w!("LastUsedTimeStart")).unwrap_or(0);
            if start != 0
                && self.qword(child, w!("LastUsedTimeStop")) == Some(0)
                && is_call_app(&String::from_utf16_lossy(&child[..child.len() - 1]))
            {
                return true;
            }
            descend
                && String::from_utf16_lossy(&child[..child.len() - 1]) == "NonPackaged"
                && Key::open(self.0, PCWSTR(child.as_ptr())).is_some_and(|k| k.any_in_use(false))
        })
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the key was opened by `RegOpenKeyExW`.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_input_clock() {
        assert!(input_idle_ms().is_some());
    }

    #[test]
    fn only_call_apps_count_as_capture() {
        assert!(is_call_app("C:#Program Files#Zoom#bin#Zoom.exe"));
        assert!(is_call_app(
            "C:#Users#me#AppData#Local#Discord#app-1.0#Discord.exe"
        ));
        assert!(is_call_app("MicrosoftTeams_8wekyb3d8bbwe"));
        assert!(!is_call_app("C:#Windows#System32#rundll32.exe"));
        assert!(!is_call_app(
            "C:#Program Files#Realtek#Audio#RtkAudUService64.exe"
        ));
    }

    #[test]
    fn reads_capture_state_without_failing() {
        // Its value depends on the machine; it must simply not panic.
        let _ = capture_in_use();
    }
}
