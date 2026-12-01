/**
 * The microphone and call state, pushed by the backend when it changes
 * (no polling): the mute, and whether a call app uses the mic or camera.
 */
import { useSyncExternalStore } from "react";
import { getMic, onMic, type MicState } from "../../ipc/mic";

const EMPTY: MicState = { muted: null, mic: false, camera: false, since: null };
let state: MicState = EMPTY;
const listeners = new Set<() => void>();

function set(next: MicState) {
  state = next;
  for (const l of listeners) l();
}

let started = false;
function start() {
  if (started) return;
  started = true;
  getMic().then(set).catch(() => {});
  onMic(set).catch(() => {});
}

function subscribe(listener: () => void) {
  start();
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function useMic(): MicState {
  return useSyncExternalStore(subscribe, () => state);
}

/** "4:07" or "1:02:09": a call's length. */
export function callLength(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = String(total % 60).padStart(2, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${s}` : `${m}:${s}`;
}
