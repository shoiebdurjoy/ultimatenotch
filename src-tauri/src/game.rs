//! The game strip: while a fullscreen app covers the island's monitor and
//! the setting is on, the island stays as a slim strip with the PC's load
//! (CPU, GPU, memory, and the GPU's temperature and video memory on NVIDIA
//! cards), and lets every click through to the game.
//!
//! Its thread sleeps (parked) until a game starts, reads once a second
//! while one runs, and goes back to sleep after: nothing runs on the desktop.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread::Thread;
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::platform;

pub const STATS_EVENT: &str = "game://stats";
const EVERY: Duration = Duration::from_secs(1);

/// Mirrors `GameStats` in `src/ipc/game.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GameStats {
    pub cpu: Option<u8>,
    pub gpu: Option<u8>,
    pub ram: Option<u8>,
    /// °C, NVIDIA cards only.
    pub gpu_temp: Option<u8>,
    /// Video memory in use, in percent; NVIDIA cards only.
    pub vram: Option<u8>,
}

static ON: AtomicBool = AtomicBool::new(false);
static THREAD: OnceLock<Thread> = OnceLock::new();
static LAST: Mutex<GameStats> = Mutex::new(GameStats {
    cpu: None,
    gpu: None,
    ram: None,
    gpu_temp: None,
    vram: None,
});

/// CPU load between two (idle, total) readings, in percent.
pub fn cpu_percent(before: (u64, u64), now: (u64, u64)) -> Option<u8> {
    let idle = now.0.checked_sub(before.0)?;
    let total = now.1.checked_sub(before.1)?;
    (total > 0).then(|| (100 - (idle.min(total) * 100 / total)) as u8)
}

pub fn start(app: &AppHandle) {
    let app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("quiera-game".into())
        .spawn(move || {
            platform::lower_thread_priority();
            loop {
                if !ON.load(Ordering::Relaxed) {
                    std::thread::park();
                    continue;
                }
                // Opened for this game only, closed when it ends.
                let mut gpu = crate::companion::gpu_reader();
                let nvidia = nvml::Nvml::load();
                let mut before = platform::cpu_times();
                while ON.load(Ordering::Relaxed) {
                    std::thread::sleep(EVERY);
                    let now = platform::cpu_times();
                    let (temp, vram) = nvidia.as_ref().map_or((None, None), |n| n.read());
                    let stats = GameStats {
                        cpu: before.zip(now).and_then(|(b, n)| cpu_percent(b, n)),
                        gpu: gpu.as_mut().and_then(|g| g.read()).map(|p| p.min(100) as u8),
                        ram: platform::memory_load().map(|p| p.min(100) as u8),
                        gpu_temp: temp,
                        vram,
                    };
                    before = now;
                    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = stats;
                    let _ = app.emit(STATS_EVENT, stats);
                }
            }
        });
    match spawned {
        Ok(handle) => {
            let _ = THREAD.set(handle.thread().clone());
        }
        Err(e) => log::warn!("could not start the game strip: {e}"),
    }
}

/// The interface: a game took the screen (with the strip on), or left.
/// The island then lets every click through.
#[tauri::command]
pub fn game_strip(on: bool) {
    if ON.swap(on, Ordering::Relaxed) == on {
        return;
    }
    crate::island::set_ghost(on);
    if on && let Some(thread) = THREAD.get() {
        thread.unpark();
    }
}

/// The Widgets tab: CPU, memory and GPU load now, sampled over a quarter
/// second. Asked for only while the tab shows.
#[tauri::command]
pub async fn widgets_stats() -> GameStats {
    let before = platform::cpu_times();
    let mut gpu = crate::companion::gpu_reader();
    std::thread::sleep(Duration::from_millis(250));
    let now = platform::cpu_times();
    GameStats {
        cpu: before.zip(now).and_then(|(b, n)| cpu_percent(b, n)),
        gpu: gpu.as_mut().and_then(|g| g.read()).map(|p| p.min(100) as u8),
        ram: platform::memory_load().map(|p| p.min(100) as u8),
        gpu_temp: None,
        vram: None,
    }
}

#[tauri::command]
pub fn game_stats() -> GameStats {
    *LAST.lock().unwrap_or_else(|e| e.into_inner())
}

/// NVIDIA's management library, shipped with the driver: the GPU's
/// temperature and video memory without admin rights. Absent on other
/// cards, and then simply not shown.
#[cfg(windows)]
mod nvml {
    use std::ffi::c_void;

    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows::core::{s, w};

    #[repr(C)]
    #[derive(Default)]
    struct Memory {
        total: u64,
        free: u64,
        used: u64,
    }

    type Init = unsafe extern "C" fn() -> i32;
    type Handle = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
    type Temperature = unsafe extern "C" fn(*mut c_void, i32, *mut u32) -> i32;
    type MemoryInfo = unsafe extern "C" fn(*mut c_void, *mut Memory) -> i32;

    pub struct Nvml {
        device: *mut c_void,
        temperature: Temperature,
        memory: MemoryInfo,
        _lib: HMODULE,
    }

    // SAFETY: NVML is thread-safe; the handle is only used on this thread.
    unsafe impl Send for Nvml {}

    impl Nvml {
        pub fn load() -> Option<Self> {
            // SAFETY: the driver's DLL from System32; each symbol is checked,
            // and their C signatures are NVML's documented ones.
            unsafe {
                let lib = LoadLibraryW(w!("nvml.dll")).ok()?;
                let init: Init = std::mem::transmute(GetProcAddress(lib, s!("nvmlInit_v2"))?);
                let handle: Handle =
                    std::mem::transmute(GetProcAddress(lib, s!("nvmlDeviceGetHandleByIndex_v2"))?);
                let temperature: Temperature =
                    std::mem::transmute(GetProcAddress(lib, s!("nvmlDeviceGetTemperature"))?);
                let memory: MemoryInfo =
                    std::mem::transmute(GetProcAddress(lib, s!("nvmlDeviceGetMemoryInfo"))?);
                if init() != 0 {
                    return None;
                }
                let mut device = std::ptr::null_mut();
                if handle(0, &mut device) != 0 {
                    return None;
                }
                Some(Self { device, temperature, memory, _lib: lib })
            }
        }

        /// (temperature °C, video memory used %).
        pub fn read(&self) -> (Option<u8>, Option<u8>) {
            let mut temp = 0u32;
            let mut mem = Memory::default();
            // SAFETY: a live device handle and out-pointers to locals.
            unsafe {
                let t = ((self.temperature)(self.device, 0, &mut temp) == 0).then(|| temp.min(150) as u8);
                let m = ((self.memory)(self.device, &mut mem) == 0 && mem.total > 0)
                    .then(|| (mem.used * 100 / mem.total) as u8);
                (t, m)
            }
        }
    }
}

#[cfg(not(windows))]
mod nvml {
    pub struct Nvml;

    impl Nvml {
        pub fn load() -> Option<Self> {
            None
        }

        pub fn read(&self) -> (Option<u8>, Option<u8>) {
            (None, None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_load_from_two_readings() {
        assert_eq!(cpu_percent((100, 1000), (150, 1100)), Some(50));
        assert_eq!(cpu_percent((100, 1000), (200, 1100)), Some(0));
        assert_eq!(cpu_percent((100, 1000), (100, 1000)), None, "no time passed");
        assert_eq!(cpu_percent((200, 1000), (100, 1100)), None, "a reading went back");
    }

    #[test]
    fn serializes_with_the_shape_the_frontend_expects() {
        let json = serde_json::to_value(GameStats { cpu: Some(5), gpu: None, ram: Some(40), gpu_temp: Some(61), vram: None }).unwrap();
        assert_eq!(json, serde_json::json!({ "cpu": 5, "gpu": null, "ram": 40, "gpuTemp": 61, "vram": null }));
    }
}
