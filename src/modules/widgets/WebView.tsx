/** The Web tab: pinned sites; one click drops a site down in the drawer. */
import { motion } from "motion/react";
import { useSettings } from "../../settings/store";
import { useT } from "../../i18n";
import { toggleDrawer } from "../../ipc/widgets";
import "./widgets.css";

/** "github.com" from a link, for the letter tile. */
export function siteHost(url: string): string {
  try {
    return new URL(url).hostname.replace(/^www\./, "");
  } catch {
    return url;
  }
}

/** Twitch's and YouTube's own pop-out chat pages: light, and no sign-in needed to read. */
export function chatSites(twitch: string, youtube: string): { name: string; url: string }[] {
  const out: { name: string; url: string }[] = [];
  const channel = twitch.trim().replace(/^.*twitch\.tv\//i, "").replace(/[^A-Za-z0-9_]/g, "");
  if (channel) out.push({ name: "Twitch chat", url: `https://www.twitch.tv/popout/${channel}/chat?darkpopout` });
  const id = youtube.trim().match(/(?:v=|youtu\.be\/|live\/)([A-Za-z0-9_-]{11})/)?.[1] ?? youtube.trim().match(/^([A-Za-z0-9_-]{11})$/)?.[1];
  if (id) out.push({ name: "YouTube chat", url: `https://www.youtube.com/live_chat?v=${id}&is_popout=1&dark_theme=1` });
  return out;
}

export function WebView() {
  const widgets = useSettings().widgets;
  const sites = [...chatSites(widgets.twitch, widgets.youtube), ...widgets.sites];
  const t = useT().widgets;
  if (sites.length === 0) return <div className="wg-empty">{t.noSites}</div>;
  return (
    <div className="web-grid">
      {sites.slice(0, 8).map((s) => (
        <motion.button
          key={s.url}
          className="web-site"
          whileHover={{ y: -2 }}
          whileTap={{ scale: 0.95 }}
          transition={{ type: "spring", stiffness: 600, damping: 30 }}
          title={s.url}
          onClick={(e) => {
            e.stopPropagation();
            toggleDrawer(s.url).catch(() => {});
          }}
        >
          <span className="web-tile">{(s.name || siteHost(s.url)).slice(0, 1).toUpperCase()}</span>
          <span className="web-name">{s.name || siteHost(s.url)}</span>
        </motion.button>
      ))}
    </div>
  );
}

export const webSize = (count: number): [number, number, number] => [count > 4 ? 460 : 400, count > 4 ? 196 : 112, 28];
