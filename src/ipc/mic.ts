import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

/** Mirrors `MicState` in `src-tauri/src/mic.rs`. */
export interface MicState {
  /** null without a microphone. */
  muted: boolean | null;
  /** A call app uses the microphone / the camera. */
  mic: boolean;
  camera: boolean;
  /** When the call began (ms since 1970), while one is on. */
  since: number | null;
}

export const getMic = () => invoke<MicState>("mic_state");
export const toggleMic = () => invoke<void>("mic_toggle");

export function onMic(callback: (state: MicState) => void): Promise<UnlistenFn> {
  return listen<MicState>("mic://state", (event) => callback(event.payload));
}
