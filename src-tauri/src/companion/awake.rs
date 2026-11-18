//! Keep awake: the PC neither sleeps nor turns its screen off, for a while
//! or until turned off. Windows ties the request to the thread that makes
//! it, so one small thread holds it, and parks when there is none.

use std::sync::{Mutex, OnceLock};
use std::thread::Thread;
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::platform;

pub const AWAKE_EVENT: &str = "companion://awake";

/// Mirrors `AwakeState` in `src/ipc/companion.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AwakeState {
    pub on: bool,
    /// When it ends (ms since 1970); None while on until turned off.
    pub until: Option<u64>,
}

const OFF: AwakeState = AwakeState {
    on: false,
    until: None,
};

static STATE: Mutex<AwakeState> = Mutex::new(OFF);
static THREAD: OnceLock<Option<Thread>> = OnceLock::new();
static APP: OnceLock<AppHandle> = OnceLock::new();

pub fn state() -> AwakeState {
    *STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// `minutes`: None turns it off, Some(0) keeps the PC awake until turned off.
pub fn set(app: &AppHandle, minutes: Option<u32>, now: u64) -> AwakeState {
    let next = match minutes {
        None => OFF,
        Some(0) => AwakeState {
            on: true,
            until: None,
        },
        Some(m) => AwakeState {
            on: true,
            until: Some(now + u64::from(m) * 60_000),
        },
    };
    *STATE.lock().unwrap_or_else(|e| e.into_inner()) = next;
    let _ = APP.set(app.clone());
    // Turning it off before it was ever on needs no thread.
    if (next.on || THREAD.get().is_some())
        && let Some(thread) = holder()
    {
        thread.unpark();
    }
    let _ = app.emit(AWAKE_EVENT, next);
    next
}

/// The thread holding the request, started the first time it is asked for.
fn holder() -> Option<&'static Thread> {
    THREAD
        .get_or_init(|| {
            std::thread::Builder::new()
                .name("keep-awake".into())
                .spawn(hold)
                .map(|h| h.thread().clone())
                .inspect_err(|e| log::error!("could not start keep awake: {e}"))
                .ok()
        })
        .as_ref()
}

fn hold() {
    let mut holding = false;
    loop {
        let wanted = state();
        let now = super::now_ms();
        let expired = wanted.until.is_some_and(|until| now >= until);
        if expired {
            // Only if nobody changed it meanwhile: a new choice is never erased.
            let reset = {
                let mut current = STATE.lock().unwrap_or_else(|e| e.into_inner());
                let still = *current == wanted;
                if still {
                    *current = OFF;
                }
                still
            };
            if !reset {
                continue;
            }
            if let Some(app) = APP.get() {
                let _ = app.emit(AWAKE_EVENT, OFF);
            }
        }
        let on = wanted.on && !expired;
        if on != holding {
            platform::hold_awake(on);
            holding = on;
        }
        match (on, wanted.until) {
            (true, Some(until)) => {
                let left = until.saturating_sub(now).max(200);
                std::thread::park_timeout(Duration::from_millis(left));
            }
            _ => std::thread::park(),
        }
    }
}
