import { useEffect, useState } from "react";
import type { Size } from "../../island/geometry";
import { formatClock, formatDay, msUntilNextMinute } from "./time";
import { localeOf, resolveLang } from "../../i18n";
import { useSettings } from "../../settings/store";
import { callLength, useMic } from "../mic/store";
import { useObs } from "../stream/obs";
import "./clock.css";

/** The open panel when nothing plays: time and date. */
export const CLOCK_PANEL_SIZE: Size = [260, 92, 26];

/** The current time, re-rendering once a minute, on the minute. */
function useNow(): Date {
  const [now, setNow] = useState(() => new Date());
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout>;
    const tick = () => {
      const date = new Date();
      setNow(date);
      timer = setTimeout(tick, msUntilNextMinute(date));
    };
    timer = setTimeout(tick, msUntilNextMinute(new Date()));
    return () => clearTimeout(timer);
  }, []);
  return now;
}

/** Windows' own date format, unless a language is chosen in the settings. */
function useLocale(): string | undefined {
  const language = useSettings().general.language;
  return language === "system" ? undefined : localeOf(resolveLang(language));
}

/** Ticks every second, only while `on`: a call's length. */
function useSecondTick(on: boolean): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!on) return;
    setNow(Date.now());
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [on]);
  return now;
}

/**
 * The pill at rest: the time. On a call, as on a phone: a dot (green for
 * the camera, orange for the microphone) and the call's length; a muted
 * microphone shows struck through, in red.
 */
export function IdleClock() {
  const now = useNow();
  const locale = useLocale();
  const mic = useMic();
  const obs = useObs();
  // OBS recording or live comes first: it is what you must not forget.
  const rec = obs.recording ?? obs.streaming;
  const since = rec ?? mic.since;
  const call = since !== null;
  const tick = useSecondTick(call);
  return (
    <div className={`clock-idle ${call ? "clock-idle--call" : ""}`}>
      {call && <span className={`clock-call-dot ${rec !== null ? "clock-call-dot--rec" : mic.camera ? "clock-call-dot--camera" : ""}`} aria-hidden="true" />}
      {rec !== null && <span className="clock-rec">{obs.recording !== null ? "REC" : "LIVE"}</span>}
      {call ? (
        <span className="clock-call-time">{callLength(tick - (since ?? tick))}</span>
      ) : (
        <time dateTime={now.toISOString()}>{formatClock(now, locale)}</time>
      )}
      {mic.muted && (
        <svg className="clock-mic-off" viewBox="0 0 24 24" width="12" height="12" fill="none" stroke="currentColor" strokeWidth="2.4" strokeLinecap="round" aria-label="Microphone off">
          <rect x="9" y="3" width="6" height="11" rx="3" />
          <path d="M5.5 11a6.5 6.5 0 0 0 13 0M4 4l16 16" />
        </svg>
      )}
    </div>
  );
}

/** Open without music: the time, large, and the day. */
export function ClockPanel() {
  const now = useNow();
  const locale = useLocale();
  return (
    <div className="clock-panel">
      <time className="clock-panel-time" dateTime={now.toISOString()}>
        {formatClock(now, locale)}
      </time>
      <span className="clock-panel-day">{formatDay(now, locale)}</span>
    </div>
  );
}
