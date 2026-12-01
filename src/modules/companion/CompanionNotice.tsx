import type { Size } from "../../island/geometry";
import type { PetSettings } from "../../ipc/settings";
import { Pet, type PetMood } from "./pet/Pet";

/** Something the companion says: a nudge, a reminder, a focus session ending… */
export interface Notice {
  /** A new key replays the entrance; the same key updates in place. */
  key: string;
  mood: PetMood;
  title: string;
  text: string;
  /** Answers; none for a notice that only informs. */
  buttons?: { label: string; main?: boolean; run(): void }[];
  /** How long it stays if left alone; the pointer on it keeps it. */
  ms: number;
}

/** With answers: two lines, then the buttons. Without: two lines. */
export const NOTICE_SIZE: Size = [372, 92, 28];
export const NOTICE_INFO_SIZE: Size = [340, 56, 26];

export const noticeSize = (notice: Notice | null): Size => (notice?.buttons?.length ? NOTICE_SIZE : NOTICE_INFO_SIZE);

const stop = (run: () => void) => (e: React.MouseEvent) => {
  e.stopPropagation();
  run();
};

export function CompanionNotice({ notice, pet, reduced }: { notice: Notice; pet: PetSettings; reduced: boolean }) {
  const { buttons = [] } = notice;
  return (
    <div className={`nudge ${buttons.length ? "" : "nudge--info"}`}>
      <div className="nudge-head">
        <Pet kind={pet.kind} theme={pet.theme} mood={notice.mood} still={reduced} tempo={pet.tempo} frame="tight" className="nudge-pet" />
        <span className="nudge-text">
          <span className="nudge-title">{notice.title}</span>
          <span className="nudge-sub">{notice.text}</span>
        </span>
      </div>
      {buttons.length > 0 && (
        <div className="nudge-answers">
          {buttons.map((b) => (
            <button key={b.label} className={`nudge-button ${b.main ? "nudge-button--main" : ""}`} onClick={stop(b.run)}>
              {b.label}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
