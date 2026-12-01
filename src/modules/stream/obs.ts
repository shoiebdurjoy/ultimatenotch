/**
 * OBS Studio's WebSocket (v5, built into OBS 28+): whether OBS records or
 * streams, and since when. One socket to this PC only (127.0.0.1); it
 * retries gently while OBS is closed (every 15 s, no busy loop), and only
 * while the setting is on.
 */
import { useEffect, useSyncExternalStore } from "react";
import { useSettings } from "../../settings/store";

export interface ObsState {
  connected: boolean;
  /** ms since 1970 when recording began, while it records. */
  recording: number | null;
  streaming: number | null;
}

const EMPTY: ObsState = { connected: false, recording: null, streaming: null };
let state: ObsState = EMPTY;
const listeners = new Set<() => void>();

function set(patch: Partial<ObsState>) {
  state = { ...state, ...patch };
  for (const l of listeners) l();
}

async function sha256b64(text: string): Promise<string> {
  const hash = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text));
  return btoa(String.fromCharCode(...new Uint8Array(hash)));
}

/** OBS's challenge answer: b64(sha256(b64(sha256(password + salt)) + challenge)). */
export async function obsAuth(password: string, salt: string, challenge: string): Promise<string> {
  return sha256b64((await sha256b64(password + salt)) + challenge);
}

/** Subscriptions: Outputs (record / stream state changes) only. */
const OUTPUTS = 1 << 6;
const RETRY_MS = 15_000;

function connect(port: number, password: string): () => void {
  let socket: WebSocket | null = null;
  let retry: ReturnType<typeof setTimeout> | undefined;
  let stopped = false;
  const open = () => {
    if (stopped) return;
    socket = new WebSocket(`ws://127.0.0.1:${port}`);
    socket.onmessage = async (e) => {
      const msg = JSON.parse(String(e.data));
      if (msg.op === 0) {
        // Hello: identify, answering the password challenge if one is asked.
        const auth = msg.d.authentication;
        const d: Record<string, unknown> = { rpcVersion: 1, eventSubscriptions: OUTPUTS };
        if (auth) d.authentication = await obsAuth(password, auth.salt, auth.challenge);
        socket?.send(JSON.stringify({ op: 1, d }));
      } else if (msg.op === 2) {
        set({ connected: true });
        // Already recording or streaming when we connect: ask.
        socket?.send(JSON.stringify({ op: 6, d: { requestType: "GetRecordStatus", requestId: "rec" } }));
        socket?.send(JSON.stringify({ op: 6, d: { requestType: "GetStreamStatus", requestId: "stream" } }));
      } else if (msg.op === 7) {
        const r = msg.d.responseData ?? {};
        const since = (active: boolean, ms: number | undefined) => (active ? Date.now() - (ms ?? 0) : null);
        if (msg.d.requestId === "rec") set({ recording: since(r.outputActive, r.outputDuration) });
        if (msg.d.requestId === "stream") set({ streaming: since(r.outputActive, r.outputDuration) });
      } else if (msg.op === 5) {
        const { eventType, eventData } = msg.d;
        if (eventType === "RecordStateChanged") set({ recording: eventData.outputActive ? (state.recording ?? Date.now()) : null });
        if (eventType === "StreamStateChanged") set({ streaming: eventData.outputActive ? (state.streaming ?? Date.now()) : null });
      }
    };
    socket.onclose = () => {
      set(EMPTY);
      if (!stopped) retry = setTimeout(open, RETRY_MS);
    };
  };
  open();
  return () => {
    stopped = true;
    clearTimeout(retry);
    socket?.close();
    set(EMPTY);
  };
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** OBS's state; connects while the setting is on. Call from one place (the island). */
export function useObsConnection(): void {
  const obs = useSettings().widgets.obs;
  useEffect(() => (obs.enabled ? connect(obs.port, obs.password) : undefined), [obs.enabled, obs.port, obs.password]);
}

export function useObs(): ObsState {
  return useSyncExternalStore(subscribe, () => state);
}
