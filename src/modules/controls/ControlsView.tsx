import { useEffect, useRef, useState, type ReactNode } from "react";
import { AnimatePresence, motion } from "motion/react";
import * as ctl from "../../ipc/controls";
import type { BtDevice, Controls, NetworkPanel, PowerMode, RadioKind } from "../../ipc/controls";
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

function Toggle({
  kind,
  on,
  subtitle,
  open,
  onExpand,
}: {
  kind: RadioKind;
  on: boolean;
  subtitle?: string | null;
  open: boolean;
  onExpand: () => void;
}) {
  const t = useT().controls;
  const [pending, setPending] = useState<boolean | null>(null);
  const shown = pending ?? on;
  const toggleRadio = (e: React.MouseEvent) => {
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
  };
  return (
    <div className={`ctl-toggle ${shown ? "ctl-toggle--on" : ""} ${open ? "ctl-toggle--open" : ""}`}>
      <motion.button
        className="ctl-toggle-icon"
        aria-pressed={shown}
        title={`${RADIOS[kind].label}: ${shown ? t.on : t.off}`}
        whileTap={{ scale: 0.9 }}
        transition={spring}
        onClick={toggleRadio}
      >
        {RADIOS[kind].icon}
      </motion.button>
      <button
        className="ctl-toggle-more"
        onClick={(e) => {
          e.stopPropagation();
          onExpand();
        }}
      >
        <span className="ctl-toggle-text">
          <span className="ctl-toggle-label">{RADIOS[kind].label}</span>
          <span className="ctl-toggle-state">{shown ? (subtitle || t.on) : t.off}</span>
        </span>
        <Chevron open={open} />
      </button>
    </div>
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
      onWheel={(e) => {
        e.stopPropagation();
        const step = e.deltaY < 0 ? 4 : -4;
        const next = Math.min(Math.max(value + step, 0), 100);
        setLocal({ level: next, at: Date.now() });
        onLevel(next);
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

type Drawer = "wifi" | "bluetooth" | "network" | "displays" | null;

function formatSpeed(mbps: number | null): string {
  if (!mbps) return "";
  return mbps >= 1000 ? `${(mbps / 1000).toFixed(mbps % 1000 === 0 ? 0 : 1)} Gbps` : `${mbps} Mbps`;
}

function EthernetIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.1" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <rect x="4" y="4" width="16" height="16" rx="3" />
      <path d="M8 9v3M12 9v3M16 9v3M9 16h6" />
    </svg>
  );
}

/** The Controls tab: radios, network, audio output, master and app volumes. */
export function ControlsView() {
  const t = useT().controls;
  const controls = useControls();
  const outputsOpen = useOutputsOpen();
  const screen = useScreen();
  const [drawer, setDrawer] = useState<Drawer>(null);
  const [net, setNet] = useState<NetworkPanel | null>(null);
  const [bt, setBt] = useState<BtDevice[] | null>(null);
  const [connecting, setConnecting] = useState<string | null>(null);

  const loadNet = () => ctl.getNetwork().then(setNet).catch(ignore);
  const loadBt = () => ctl.getBluetoothDevices().then(setBt).catch(ignore);

  useEffect(() => {
    loadNet();
    loadBt();
  }, []);

  if (!controls) return <div className="ctl" />;
  const { radios, outputs, volume, apps } = controls;
  const current = outputs.find((o) => o.default);

  const toggleDrawer = (next: Drawer) => {
    setDrawer((cur) => {
      const opening = cur === next ? null : next;
      setOutputsOpen(opening !== null);
      if (opening === "wifi" || opening === "network") loadNet();
      if (opening === "bluetooth") loadBt();
      return opening;
    });
  };
  const closeDrawer = () => {
    setDrawer(null);
    setOutputsOpen(false);
  };
  const drawerActive = drawer !== null || outputsOpen;

  const btDevices = (bt ?? []).filter((d) => !/RFCOMM|Enumerator|Transport Driver/i.test(d.name));
  const btConnected = btDevices.filter((d) => d.connected);
  const btSubtitle = btConnected.length === 1 ? btConnected[0].name : btConnected.length > 1 ? `${btConnected.length} connected` : null;
  const wifiSubtitle = net?.wifiSsid ? `${net.wifiSsid}${net.wifiSignal != null ? ` · ${net.wifiSignal}%` : ""}` : null;
  const eth = net?.ethernet ?? null;

  return (
    <div className={`ctl ${drawerActive ? "ctl--drawer" : ""}`}>
      <div className="ctl-toggles">
        {radios.map((r) => (
          <Toggle
            key={r.kind}
            kind={r.kind}
            on={r.on}
            subtitle={r.kind === "wifi" ? wifiSubtitle : btSubtitle}
            open={drawer === r.kind}
            onExpand={() => toggleDrawer(r.kind)}
          />
        ))}
        {eth && (
          <motion.button
            className={`ctl-eth ${eth.up ? "ctl-eth--on" : ""} ${drawer === "network" ? "ctl-toggle--open" : ""}`}
            title={`${eth.name}${eth.up && eth.speedMbps ? ` · ${formatSpeed(eth.speedMbps)}` : ""}`}
            whileTap={{ scale: 0.96 }}
            transition={spring}
            onClick={(e) => {
              e.stopPropagation();
              toggleDrawer("network");
            }}
          >
            <span className="ctl-toggle-icon">
              <EthernetIcon />
            </span>
            <span className="ctl-toggle-text">
              <span className="ctl-toggle-label">Ethernet</span>
              <span className="ctl-toggle-state">{eth.up ? (formatSpeed(eth.speedMbps) || "Connected") : "Off"}</span>
            </span>
          </motion.button>
        )}
      </div>

      {!drawerActive && (
        <>
          <QuickChips />

          {outputs.length > 0 && (
            <motion.button
              className="ctl-current"
              whileTap={{ scale: 0.98 }}
              transition={spring}
              onClick={(e) => {
                e.stopPropagation();
                setDrawer(null);
                setOutputsOpen(true);
              }}
            >
              {current && <OutputIcon form={current.form} />}
              <span className="ctl-current-label">{t.output}</span>
              <span className="ctl-current-name">{current?.name ?? t.noOutput}</span>
              <Chevron open={false} />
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
              <PillSlider
                big
                level={screen.brightness}
                muted={false}
                label={t.brightness}
                onLevel={(l) => {
                  patchScreen({ brightness: l, displays: (screen.displays ?? []).map((d) => ({ ...d, level: l })) });
                  ctl.setBrightness(l).catch(ignore);
                }}
              >
                {(screen.displays ?? []).length >= 2 ? (
                  <button
                    className="ctl-pill-icon"
                    title="Per-display brightness"
                    aria-label="Per-display brightness"
                    onPointerDown={(e) => e.stopPropagation()}
                    onClick={(e) => {
                      e.stopPropagation();
                      refreshScreen();
                      toggleDrawer("displays");
                    }}
                  >
                    <SunIcon size={17} />
                  </button>
                ) : (
                  <span className="ctl-pill-icon">
                    <SunIcon size={17} />
                  </span>
                )}
                <span className="ctl-pill-label">
                  {t.brightness}
                  {(screen.displays ?? []).length >= 2 ? ` · ${screen.displays.length}` : ""}
                </span>
              </PillSlider>
            )}
          </div>
        </>
      )}

      <AnimatePresence mode="wait" initial={false}>
        {drawer === "wifi" ? (
          <motion.div key="wifi" className="ctl-section ctl-section--tall" initial={{ opacity: 0, y: -4 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, y: -4 }} transition={{ duration: 0.14 }}>
            <div className="ctl-caption-row">
              <div className="ctl-caption-left">
                <button className="ctl-back" onClick={(e) => { e.stopPropagation(); closeDrawer(); }}>‹ Back</button>
                <span className="ctl-caption">Wi-Fi Networks</span>
              </div>
              <button className="ctl-link" onClick={(e) => { e.stopPropagation(); ctl.openWindowsSettings("wifi").catch(ignore); }}>Settings ›</button>
            </div>
            <div className="ctl-list ctl-list--tall">
              {(net?.wifiNetworks ?? []).length === 0 ? (
                <div className="ctl-empty">No Wi-Fi networks found</div>
              ) : (
                (net?.wifiNetworks ?? []).map((w) => (
                  <button
                    key={w.ssid}
                    className={`ctl-output ${w.connected ? "ctl-output--on" : ""}`}
                    onClick={(e) => {
                      e.stopPropagation();
                      if (w.connected) return;
                      setConnecting(w.ssid);
                      ctl.connectWifi(w.ssid).catch(ignore).finally(() => setTimeout(() => { setConnecting(null); loadNet(); }, 1800));
                    }}
                  >
                    <WifiIcon size={14} />
                    <span className="ctl-output-name">{w.ssid}</span>
                    <span className="ctl-meta">{connecting === w.ssid ? "…" : `${w.signal}%${w.secured ? " 🔒" : ""}`}</span>
                    {w.connected && <span className="ctl-check">✓</span>}
                  </button>
                ))
              )}
            </div>
          </motion.div>
        ) : drawer === "bluetooth" ? (
          <motion.div key="bluetooth" className="ctl-section ctl-section--tall" initial={{ opacity: 0, y: -4 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, y: -4 }} transition={{ duration: 0.14 }}>
            <div className="ctl-caption-row">
              <div className="ctl-caption-left">
                <button className="ctl-back" onClick={(e) => { e.stopPropagation(); closeDrawer(); }}>‹ Back</button>
                <span className="ctl-caption">Bluetooth Devices</span>
              </div>
              <button className="ctl-link" onClick={(e) => { e.stopPropagation(); ctl.openWindowsSettings("bluetooth").catch(ignore); }}>Settings ›</button>
            </div>
            <div className="ctl-list ctl-list--tall">
              {btDevices.length === 0 ? (
                <div className="ctl-empty">No paired Bluetooth devices</div>
              ) : (
                btDevices.map((d) => (
                  <button
                    key={d.name}
                    className={`ctl-output ${d.connected ? "ctl-output--on" : ""}`}
                    onClick={(e) => { e.stopPropagation(); ctl.openWindowsSettings("bluetooth").catch(ignore); }}
                  >
                    <BluetoothIcon size={14} />
                    <span className="ctl-output-name">{d.name}</span>
                    <span className="ctl-meta">{d.battery != null ? `${d.battery}%` : d.connected ? "Connected" : "Paired"}</span>
                  </button>
                ))
              )}
            </div>
          </motion.div>
        ) : drawer === "network" ? (
          <motion.div key="network" className="ctl-section ctl-section--tall" initial={{ opacity: 0, y: -4 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, y: -4 }} transition={{ duration: 0.14 }}>
            <div className="ctl-caption-row">
              <div className="ctl-caption-left">
                <button className="ctl-back" onClick={(e) => { e.stopPropagation(); closeDrawer(); }}>‹ Back</button>
                <span className="ctl-caption">Network Links</span>
              </div>
              <button className="ctl-link" onClick={(e) => { e.stopPropagation(); ctl.openWindowsSettings("ethernet").catch(ignore); }}>Settings ›</button>
            </div>
            <div className="ctl-list ctl-list--tall">
              {eth && (
                <button className={`ctl-output ${eth.up ? "ctl-output--on" : ""}`} onClick={(e) => { e.stopPropagation(); ctl.openWindowsSettings("ethernet").catch(ignore); }}>
                  <EthernetIcon />
                  <span className="ctl-output-name">{eth.name}</span>
                  <span className="ctl-meta">{eth.up ? [formatSpeed(eth.speedMbps), eth.ip].filter(Boolean).join(" · ") : "Disconnected"}</span>
                </button>
              )}
              <button className={`ctl-output ${net?.wifiSsid ? "ctl-output--on" : ""}`} onClick={(e) => { e.stopPropagation(); toggleDrawer("wifi"); }}>
                <WifiIcon size={14} />
                <span className="ctl-output-name">{net?.wifiSsid ?? "Wi-Fi"}</span>
                <span className="ctl-meta">{net?.wifiSsid ? [net.wifiSignal != null ? `${net.wifiSignal}%` : "", net.wifiIp].filter(Boolean).join(" · ") : "Not connected"}</span>
              </button>
            </div>
          </motion.div>
        ) : drawer === "displays" ? (
          <motion.div key="displays" className="ctl-section ctl-section--tall" initial={{ opacity: 0, y: -4 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, y: -4 }} transition={{ duration: 0.14 }}>
            <div className="ctl-caption-row">
              <div className="ctl-caption-left">
                <button className="ctl-back" onClick={(e) => { e.stopPropagation(); closeDrawer(); }}>‹ Back</button>
                <span className="ctl-caption">Display Brightness</span>
              </div>
              <button className="ctl-link" onClick={(e) => { e.stopPropagation(); refreshScreen(); }}>Refresh</button>
            </div>
            <div className="ctl-list ctl-list--tall">
              {(screen?.displays ?? []).map((d) => (
                <PillSlider
                  key={d.id}
                  level={d.level}
                  muted={false}
                  label={d.name}
                  onLevel={(l) => {
                    const next = (screen?.displays ?? []).map((x) => (x.id === d.id ? { ...x, level: l } : x));
                    patchScreen({ displays: next, brightness: next[0]?.level ?? l });
                    ctl.setDisplayBrightness(d.id, l).catch(ignore);
                  }}
                >
                  <span className="ctl-pill-icon">
                    <SunIcon size={15} />
                  </span>
                  <span className="ctl-pill-label">{d.name}</span>
                </PillSlider>
              ))}
            </div>
          </motion.div>
        ) : outputsOpen ? (
          <motion.div key="outputs" className="ctl-section ctl-section--tall" initial={{ opacity: 0, y: -4 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, y: -4 }} transition={{ duration: 0.14 }}>
            <div className="ctl-caption-row">
              <div className="ctl-caption-left">
                <button className="ctl-back" onClick={(e) => { e.stopPropagation(); closeDrawer(); }}>‹ Back</button>
                <span className="ctl-caption">{t.outputs}</span>
              </div>
              <button className="ctl-link" onClick={(e) => { e.stopPropagation(); ctl.openWindowsSettings("sound").catch(ignore); }}>Settings ›</button>
            </div>
            <OutputList outputs={outputs} />
          </motion.div>
        ) : (
          apps.length > 0 && (
            <motion.div key="apps" className="ctl-section" initial={{ opacity: 0, y: 4 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, y: 4 }} transition={{ duration: 0.14 }}>
              <div className="ctl-caption">{t.apps}</div>
              <AppList apps={apps} />
            </motion.div>
          )
        )}
      </AnimatePresence>
    </div>
  );
}
