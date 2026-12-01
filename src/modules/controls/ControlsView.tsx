import { useRef, useState, type ReactNode } from "react";
import { AnimatePresence, motion } from "motion/react";
import * as ctl from "../../ipc/controls";
import type { Controls, PowerMode, RadioKind } from "../../ipc/controls";
import { toggleMic } from "../../ipc/mic";
import { useMic } from "../mic/store";
import { levelAt, shownLevel } from "./format";
import { BluetoothIcon, BoltIcon, HeadphonesIcon, MicIcon, MoonIcon, SpeakerIcon, SunIcon, WifiIcon } from "./icons";
import { patchScreen, refreshControls, refreshScreen, setOutputsOpen, useControls, useOutputsOpen, useScreen } from "./store";
import { useT } from "../../i18n";
import "./controls.css";

const ignore = () => {};
/** Volume changes sent while dragging, at most this often. */
const SEND_MS = 50;
const spring = { type: "spring", stiffness: 520, damping: 38 } as const;

const RADIOS: Record<RadioKind, { label: string; icon: ReactNode }> = {
  wifi: { label: "Wi-Fi", icon: <WifiIcon size={17} /> },
  bluetooth: { label: "Bluetooth", icon: <BluetoothIcon size={17} /> },
};

function Toggle({ kind, on }: { kind: RadioKind; on: boolean }) {
  const t = useT().controls;
  const [pending, setPending] = useState<boolean | null>(null);
  const shown = pending ?? on;
  return (
    <motion.button
      className={`ctl-toggle ${shown ? "ctl-toggle--on" : ""}`}
      aria-pressed={shown}
      whileTap={{ scale: 0.96 }}
      transition={spring}
      onClick={(e) => {
        e.stopPropagation();
        setPending(!shown);
        ctl
          .setRadio(kind, !shown)
          .catch(ignore)
          .finally(() => {
            refreshControls();
            // The radio takes a moment to report its new state.
            setTimeout(() => setPending(null), 1500);
          });
      }}
    >
      <span className="ctl-toggle-icon">{RADIOS[kind].icon}</span>
      <span className="ctl-toggle-text">
        <span className="ctl-toggle-label">{RADIOS[kind].label}</span>
        <span className="ctl-toggle-state">{shown ? t.on : t.off}</span>
      </span>
    </motion.button>
  );
}

/**
 * A volume as a pill to drag anywhere on, filled to its level, with its
 * label inside. Sends while dragging (without flooding) and on release.
 */
function PillSlider({
  level,
  muted,
  label,
  big = false,
  onLevel,
  children,
}: {
  level: number;
  muted: boolean;
  label: string;
  big?: boolean;
  onLevel(level: number): void;
  children: ReactNode;
}) {
  const t = useT().controls;
  const [local, setLocal] = useState<{ level: number; at: number }>();
  const [dragging, setDragging] = useState(false);
  const last = useRef(0);
  const value = muted ? 0 : shownLevel(level, local, Date.now());

  const set = (e: React.PointerEvent<HTMLDivElement>, force: boolean) => {
    const box = e.currentTarget.getBoundingClientRect();
    const next = levelAt(e.clientX, box.left, box.width);
    setLocal({ level: next, at: Date.now() });
    if (force || Date.now() - last.current >= SEND_MS) {
      last.current = Date.now();
      onLevel(next);
    }
  };

  return (
    <div
      className={`ctl-pill ${big ? "ctl-pill--big" : ""} ${muted ? "ctl-pill--muted" : ""} ${dragging ? "ctl-pill--drag" : ""}`}
      role="slider"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={value}
      tabIndex={0}
      onClick={(e) => e.stopPropagation()}
      onPointerDown={(e) => {
        e.stopPropagation();
        e.currentTarget.setPointerCapture(e.pointerId);
        setDragging(true);
        set(e, false);
      }}
      onPointerMove={(e) => dragging && set(e, false)}
      onPointerUp={(e) => {
        if (!dragging) return;
        setDragging(false);
        set(e, true);
      }}
      onKeyDown={(e) => {
        const step = e.key === "ArrowRight" || e.key === "ArrowUp" ? 5 : e.key === "ArrowLeft" || e.key === "ArrowDown" ? -5 : 0;
        if (!step) return;
        e.preventDefault();
        const next = Math.min(Math.max(value + step, 0), 100);
        setLocal({ level: next, at: Date.now() });
        onLevel(next);
      }}
    >
      <span className="ctl-pill-fill" style={{ width: `${value}%` }} />
      <span className="ctl-pill-content">
        {children}
        <span className="ctl-pill-value">{muted ? t.muted : value}</span>
      </span>
    </div>
  );
}

function OutputIcon({ form, size = 15 }: { form: string; size?: number }) {
  return form === "headphones" || form === "headset" ? <HeadphonesIcon size={size} /> : <SpeakerIcon size={size} />;
}

function Chevron({ open }: { open: boolean }) {
  return (
    <motion.svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.6" strokeLinecap="round" strokeLinejoin="round" animate={{ rotate: open ? 180 : 0 }} transition={spring} aria-hidden="true">
      <path d="m6 9 6 6 6-6" />
    </motion.svg>
  );
}

function AppIcon({ src, name }: { src: string; name: string }) {
  const [failed, setFailed] = useState(false);
  return failed ? (
    <span className="ctl-app-icon ctl-app-icon--letter">{name.slice(0, 1).toUpperCase()}</span>
  ) : (
    <img className="ctl-app-icon" src={src} alt="" draggable={false} onError={() => setFailed(true)} />
  );
}

function OutputList({ outputs }: { outputs: Controls["outputs"] }) {
  const [chosen, setChosen] = useState<string | null>(null);
  return (
    <div className="ctl-list">
      {outputs.map((o) => {
        const active = chosen ? chosen === o.id : o.default;
        return (
          <motion.button
            key={o.id}
            layout="position"
            className={`ctl-output ${active ? "ctl-output--on" : ""}`}
            title={o.name}
            whileTap={{ scale: 0.98 }}
            onClick={(e) => {
              e.stopPropagation();
              setChosen(o.id);
              ctl
                .setOutput(o.id)
                .catch(ignore)
                .finally(() => {
                  refreshControls();
                  setTimeout(() => {
                    setChosen(null);
                    setOutputsOpen(false);
                  }, 350);
                });
            }}
          >
            <OutputIcon form={o.form} />
            <span className="ctl-output-name">{o.name}</span>
            {active && (
              <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                <path d="m5 12.5 4.5 4.5L19 7.5" />
              </svg>
            )}
          </motion.button>
        );
      })}
    </div>
  );
}

function AppList({ apps }: { apps: Controls["apps"] }) {
  const t = useT().controls;
  return (
    <div className="ctl-list">
      <AnimatePresence initial={false}>
        {apps.map((a) => (
          <motion.div
            key={a.key}
            layout="position"
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0 }}
            transition={spring}
          >
            <PillSlider level={a.level} muted={a.muted} label={t.appVolume(a.name)} onLevel={(l) => ctl.setAppVolume(a.key, l).catch(ignore)}>
              <button
                className="ctl-pill-icon"
                title={a.muted ? t.unmuteApp(a.name) : t.muteApp(a.name)}
                onPointerDown={(e) => e.stopPropagation()}
                onClick={(e) => {
                  e.stopPropagation();
                  ctl.setAppMute(a.key, !a.muted).catch(ignore).finally(refreshControls);
                }}
              >
                <AppIcon src={a.icon} name={a.name} />
              </button>
              <span className="ctl-pill-label">{a.name}</span>
            </PillSlider>
          </motion.div>
        ))}
      </AnimatePresence>
    </div>
  );
}

const NEXT_POWER: Record<PowerMode, PowerMode> = { efficiency: "balanced", balanced: "performance", performance: "efficiency" };
/** The warm screen's strength when switched on. */
const WARM_ON = 60;

/** Mic, warm screen and power mode: one tap each. */
function QuickChips() {
  const t = useT().controls;
  const mic = useMic();
  const screen = useScreen();
  const warm = (screen?.warmth ?? 0) > 0;
  const power = screen?.power ?? null;
  const tap = (fn: () => void) => (e: React.MouseEvent) => {
    e.stopPropagation();
    fn();
  };
  return (
    <div className="ctl-chips">
      <motion.button
        className={`ctl-chip ${mic.muted ? "ctl-chip--alert" : ""}`}
        whileTap={{ scale: 0.95 }}
        transition={spring}
        disabled={mic.muted === null}
        title={t.micHint}
        aria-pressed={mic.muted === true}
        onClick={tap(() => toggleMic().catch(ignore))}
      >
        <MicIcon size={16} muted={mic.muted === true} />
        {mic.muted ? t.micMuted : t.mic}
      </motion.button>
      <motion.button
        className={`ctl-chip ${warm ? "ctl-chip--warm" : ""}`}
        whileTap={{ scale: 0.95 }}
        transition={spring}
        disabled={!screen}
        title={t.warmHint}
        aria-pressed={warm}
        onClick={tap(() => {
          const level = warm ? 0 : WARM_ON;
          patchScreen({ warmth: level });
          ctl.setWarmth(level).catch(() => refreshScreen());
        })}
      >
        <MoonIcon size={15} />
        {t.warm}
      </motion.button>
      <motion.button
        className={`ctl-chip ${power === "performance" ? "ctl-chip--perf" : power === "efficiency" ? "ctl-chip--eco" : ""}`}
        whileTap={{ scale: 0.95 }}
        transition={spring}
        disabled={!power}
        title={t.powerHint}
        onClick={tap(() => {
          if (!power) return;
          const next = NEXT_POWER[power];
          patchScreen({ power: next });
          ctl.setPower(next).catch(() => refreshScreen());
        })}
      >
        <BoltIcon size={15} />
        {power ? t.power[power] : t.power.balanced}
      </motion.button>
    </div>
  );
}

/** The Controls tab: radios, audio output, master and app volumes. */
export function ControlsView() {
  const t = useT().controls;
  const controls = useControls();
  const outputsOpen = useOutputsOpen();
  const screen = useScreen();
  if (!controls) return <div className="ctl" />;
  const { radios, outputs, volume, apps } = controls;
  const current = outputs.find((o) => o.default);

  return (
    <div className="ctl">
      <div className="ctl-toggles">
        {radios.map((r) => (
          <Toggle key={r.kind} kind={r.kind} on={r.on} />
        ))}
      </div>

      <QuickChips />

      {outputs.length > 0 && (
        <motion.button
          className={`ctl-current ${outputsOpen ? "ctl-current--open" : ""}`}
          whileTap={{ scale: 0.98 }}
          transition={spring}
          onClick={(e) => {
            e.stopPropagation();
            setOutputsOpen(!outputsOpen);
          }}
        >
          {current && <OutputIcon form={current.form} />}
          <span className="ctl-current-label">{t.output}</span>
          <span className="ctl-current-name">{current?.name ?? t.noOutput}</span>
          <Chevron open={outputsOpen} />
        </motion.button>
      )}

      <div className="ctl-row">
      {volume && (
        <PillSlider big level={volume.level} muted={volume.muted} label={t.volume} onLevel={(l) => ctl.setVolume(l).catch(ignore)}>
          <button
            className="ctl-pill-icon"
            aria-label={volume.muted ? t.unmute : t.mute}
            onPointerDown={(e) => e.stopPropagation()}
            onClick={(e) => {
              e.stopPropagation();
              ctl.setMute(!volume.muted).catch(ignore).finally(refreshControls);
            }}
          >
            <SpeakerIcon size={17} muted={volume.muted} />
          </button>
          <span className="ctl-pill-label">{t.volume}</span>
        </PillSlider>
      )}
      {screen?.brightness != null && (
        <PillSlider big level={screen.brightness} muted={false} label={t.brightness} onLevel={(l) => ctl.setBrightness(l).catch(ignore)}>
          <span className="ctl-pill-icon">
            <SunIcon size={17} />
          </span>
          <span className="ctl-pill-label">{t.brightness}</span>
        </PillSlider>
      )}
      </div>

      <AnimatePresence mode="wait" initial={false}>
        {outputsOpen ? (
          <motion.div key="outputs" className="ctl-section" initial={{ opacity: 0, y: -6 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, y: -6 }} transition={{ duration: 0.16 }}>
            <div className="ctl-caption">{t.outputs}</div>
            <OutputList outputs={outputs} />
          </motion.div>
        ) : (
          apps.length > 0 && (
            <motion.div key="apps" className="ctl-section" initial={{ opacity: 0, y: 6 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, y: 6 }} transition={{ duration: 0.16 }}>
              <div className="ctl-caption">{t.apps}</div>
              <AppList apps={apps} />
            </motion.div>
          )
        )}
      </AnimatePresence>
    </div>
  );
}
