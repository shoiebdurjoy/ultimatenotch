/**
 * The Dock: Start, your pinned apps and the clock, in a floating pill along
 * the bottom of the screen. Icons rise a little under the pointer, like a
 * Mac dock; a click opens the app. Nothing animates at rest.
 */
import { useEffect, useMemo, useState } from "react";
import { motion } from "motion/react";
import { invoke } from "@tauri-apps/api/core";
import { getLauncherApps, launchApp, type LauncherApp } from "../ipc/launcher";
import { useSettings } from "../settings/store";
import { useGlassShape } from "../island/glass";
import "./dock.css";

const spring = { type: "spring", stiffness: 520, damping: 30 } as const;

/** The apps to show: those named in the settings, in their order. */
export function pinned(apps: LauncherApp[], names: string[]): LauncherApp[] {
  const out: LauncherApp[] = [];
  for (const name of names) {
    const wanted = name.trim().toLowerCase();
    if (!wanted) continue;
    const hit = apps.find((a) => a.name.toLowerCase() === wanted) ?? apps.find((a) => a.name.toLowerCase().startsWith(wanted));
    if (hit && !out.includes(hit)) out.push(hit);
  }
  return out.slice(0, 10);
}

function useClock(): string {
  const [now, setNow] = useState(() => new Date());
  useEffect(() => {
    let t: ReturnType<typeof setTimeout>;
    const tick = () => {
      setNow(new Date());
      t = setTimeout(tick, 60_000 - (Date.now() % 60_000) + 20);
    };
    t = setTimeout(tick, 60_000 - (Date.now() % 60_000) + 20);
    return () => clearTimeout(t);
  }, []);
  return now.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

function AppButton({ app }: { app: LauncherApp }) {
  const [failed, setFailed] = useState(false);
  return (
    <motion.button
      className="dock-app"
      title={app.name}
      whileHover={{ y: -6, scale: 1.12 }}
      whileTap={{ scale: 0.92 }}
      transition={spring}
      onClick={() => launchApp(app.key).catch(() => {})}
    >
      {failed ? <span className="dock-letter">{app.name.slice(0, 1)}</span> : <img src={app.icon} alt="" draggable={false} onError={() => setFailed(true)} />}
    </motion.button>
  );
}

export function Dock() {
  const names = useSettings().widgets.dockApps;
  const [apps, setApps] = useState<LauncherApp[]>([]);
  useEffect(() => {
    getLauncherApps().then(setApps).catch(() => {});
  }, []);
  const shown = useMemo(() => pinned(apps, names), [apps, names]);
  const time = useClock();
  const theme = useSettings().general.theme;
  useGlassShape(theme === "glass", ".dock");
  useEffect(() => {
    document.documentElement.dataset.islandTheme = theme;
  }, [theme]);
  return (
    <motion.div className="dock" initial={{ y: 70, opacity: 0 }} animate={{ y: 0, opacity: 1 }} transition={{ ...spring, delay: 0.1 }}>
      <motion.button className="dock-start" title="Start" whileTap={{ scale: 0.9 }} transition={spring} onClick={() => invoke("dock_start_menu").catch(() => {})}>
        <svg width="18" height="18" viewBox="0 0 24 24" aria-hidden="true">
          <path fill="currentColor" d="M3 3h8.5v8.5H3zM12.5 3H21v8.5h-8.5zM3 12.5h8.5V21H3zM12.5 12.5H21V21h-8.5z" />
        </svg>
      </motion.button>
      <span className="dock-sep" />
      <div className="dock-apps">
        {shown.map((a) => (
          <AppButton key={a.key} app={a} />
        ))}
      </div>
      <span className="dock-sep" />
      <span className="dock-clock">{time}</span>
    </motion.div>
  );
}
