/**
 * The companion's live state, shared by the island (the pill, focus) and
 * the open card: its counts, keep awake and the reminders. Read when the
 * companion turns on and after each change; nothing polls here.
 */
import { useSyncExternalStore } from "react";
import { getAwake, getCompanionStatus, getReminders, onAwake, type AwakeState, type CompanionStatus, type Reminder } from "../../ipc/companion";

export type CardPane = "note" | "reminders" | "usage" | "week";

export interface CompanionRuntime {
  /** The pane the card shows (a weekly review opens it on "week"). */
  pane: CardPane;
  status: CompanionStatus | null;
  awake: AwakeState;
  reminders: Reminder[];
}

const INITIAL: CompanionRuntime = { pane: "note", status: null, awake: { on: false, until: null }, reminders: [] };
let state = INITIAL;
const listeners = new Set<() => void>();

function publish(next: Partial<CompanionRuntime>) {
  state = { ...state, ...next };
  listeners.forEach((l) => l());
}

export const setCompanionStatus = (status: CompanionStatus) => publish({ status });
export const setAwakeState = (awake: AwakeState) => publish({ awake });
export const setReminderList = (reminders: Reminder[]) => publish({ reminders });
export const setCardPane = (pane: CardPane) => publish({ pane });

export function refreshCompanion(): void {
  getCompanionStatus().then(setCompanionStatus).catch(() => {});
  getAwake().then(setAwakeState).catch(() => {});
  getReminders().then(setReminderList).catch(() => {});
}

/** While the companion is on: the first read, and keep awake's changes (it can run out). */
export function startCompanionRuntime(): () => void {
  let live = true;
  let unlisten: (() => void) | undefined;
  onAwake(setAwakeState)
    .then((stop) => {
      if (live) unlisten = stop;
      else stop();
    })
    .catch(() => {});
  refreshCompanion();
  return () => {
    live = false;
    unlisten?.();
    publish(INITIAL);
  };
}

export function useCompanionRuntime(): CompanionRuntime {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => state,
  );
}
