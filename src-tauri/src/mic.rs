//! The microphone: Ctrl+Alt+M mutes every microphone at once, whatever the
//! app; the island shows the mute and, while a call app uses the camera or
//! the microphone, a dot and the call's length.
//!
//! Nothing polls: the shortcut comes from Windows, and the call state from
//! a thread that sleeps until the system's consent store changes.

use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::peeks::{self, SystemPeek};
use crate::platform;

pub const CAPTURE_EVENT: &str = "mic://state";

/// Mirrors `MicState` in `src/ipc/mic.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MicState {
    /// The default microphone is muted; None without a microphone.
    pub muted: Option<bool>,
    /// A call app uses the microphone.
    pub mic: bool,
    pub camera: bool,
    /// When the call began (ms since 1970), while one is on.
    pub since: Option<u64>,
}

static STATE: Mutex<MicState> = Mutex::new(MicState {
    muted: None,
    mic: false,
    camera: false,
    since: None,
});

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// The next state when the call apps' use changes: the call's start is
/// kept while either is still in use, and set when the first begins.
pub fn next(previous: MicState, camera: bool, mic: bool, now: u64) -> MicState {
    let on = camera || mic;
    MicState {
        camera,
        mic,
        since: on.then(|| previous.since.unwrap_or(now)),
        ..previous
    }
}

fn publish(app: &AppHandle, update: impl FnOnce(MicState) -> MicState) {
    let state = {
        let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        *state = update(*state);
        *state
    };
    let _ = app.emit(CAPTURE_EVENT, state);
}

/// Flips every microphone's mute, and shows it.
pub fn toggle(app: &AppHandle) {
    let muted = !platform::mic_muted().unwrap_or(false);
    match platform::set_mic_mute(muted) {
        Ok(()) => {
            publish(app, |s| MicState { muted: Some(muted), ..s });
            peeks::announce(app, SystemPeek::Mic { muted });
        }
        Err(e) => log::warn!("could not change the microphone: {e}"),
    }
}

pub fn start(app: &AppHandle) {
    let for_key = app.clone();
    platform::on_mic_hotkey(move || toggle(&for_key));
    apply_shortcut();
    {
        let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        state.muted = platform::mic_muted();
    }
    let for_watch = app.clone();
    platform::watch_capture(move |camera, mic| {
        // Another app may have changed the mute: read it again.
        let muted = platform::mic_muted();
        publish(&for_watch, |s| MicState { muted, ..next(s, camera, mic, now_ms()) });
    });
}

/// Holds Ctrl+Alt+M when the setting is on.
pub fn apply_shortcut() {
    let on = crate::settings::get().peeks.mic;
    if !platform::set_mic_hotkey(on) && on {
        log::warn!("Ctrl+Alt+M is taken by another app");
    }
}

#[tauri::command]
pub fn mic_state() -> MicState {
    *STATE.lock().unwrap_or_else(|e| e.into_inner())
}

#[tauri::command]
pub async fn mic_toggle(app: AppHandle) {
    toggle(&app);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_keeps_its_start_until_both_stop() {
        let s = next(MicState::default(), false, true, 1000);
        assert_eq!(s.since, Some(1000));
        let s = next(s, true, true, 5000);
        assert_eq!(s.since, Some(1000), "the camera joining keeps the start");
        let s = next(s, true, false, 9000);
        assert_eq!(s.since, Some(1000));
        let s = next(s, false, false, 9500);
        assert_eq!(s.since, None);
        assert_eq!(next(s, false, true, 20_000).since, Some(20_000));
    }

    #[test]
    fn serializes_with_the_shape_the_frontend_expects() {
        let json = serde_json::to_value(MicState { muted: Some(true), mic: true, camera: false, since: Some(7) }).unwrap();
        assert_eq!(json, serde_json::json!({ "muted": true, "mic": true, "camera": false, "since": 7 }));
    }
}
