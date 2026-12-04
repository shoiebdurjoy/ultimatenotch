/**
 * The Hub: everything Ultimate Notch adds, controlled from the island
 * itself, no settings window. Look (theme, position), the tabs (order and
 * which show), the features to turn on, the live wallpaper, the phone Deck,
 * sites and stream chat, the weather and world clocks. Every change
 * applies at once.
 */
import { useState, type ReactNode } from "react";
import { motion } from "motion/react";
import { open } from "@tauri-apps/plugin-dialog";
import { invoke } from "@tauri-apps/api/core";
import { updateSettings, useSettings } from "../../settings/store";
import type { DeskKind, Settings } from "../../ipc/settings";
import { findPlaces, setDock, setWallpaper, startDeck, stopDeck, type Place } from "../../ipc/widgets";
import type { PhoneLink } from "../../ipc/shelf";
import { orderTabs } from "../../island/tabs";
import { tabFace } from "../../island/TabBar";
import { useT } from "../../i18n";
import { getLauncherApps, type LauncherApp } from "../../ipc/launcher";
import "./hub.css";

const spring = { type: "spring", stiffness: 520, damping: 36 } as const;
const ignore = () => {};
const stop = (e: React.SyntheticEvent) => e.stopPropagation();

type W = Settings["widgets"];
type G = Settings["general"];
const DESK_KINDS: DeskKind[] = ["clock", "weather", "calendar", "stats", "todos", "media", "focus"];

const setW = (patch: Partial<W>) => updateSettings((s) => ({ ...s, widgets: { ...s.widgets, ...patch } })).catch(ignore);
const setG = (patch: Partial<G>) => updateSettings((s) => ({ ...s, general: { ...s.general, ...patch } })).catch(ignore);

const THEMES: { id: G["theme"]; swatch: string }[] = [
  { id: "black", swatch: "#000" },
  { id: "graphite", swatch: "#2a2a2e" },
  { id: "midnight", swatch: "#0f1a33" },
  { id: "glass", swatch: "linear-gradient(135deg,rgba(255,255,255,.6),rgba(255,255,255,.08))" },
];

const ZONES = ["America/New_York", "Europe/London", "Europe/Paris", "Asia/Dubai", "Asia/Kolkata", "Asia/Dhaka", "Asia/Singapore", "Asia/Tokyo", "Australia/Sydney", "America/Los_Angeles"];

/** Moves `id` one place left or right in `order`. */
export function moved(order: string[], id: string, by: -1 | 1): string[] {
  const i = order.indexOf(id);
  const j = i + by;
  if (i < 0 || j < 0 || j >= order.length) return order;
  const next = [...order];
  [next[i], next[j]] = [next[j], next[i]];
  return next;
}

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="hub-section">
      <div className="hub-title">{title}</div>
      {children}
    </section>
  );
}

/** The Dock's apps, in order: × takes one out; typing finds one to add. */
function DockApps({ w }: { w: W }) {
  const t = useT().hub;
  const [apps, setApps] = useState<LauncherApp[]>([]);
  const [query, setQuery] = useState("");
  const q = query.trim().toLowerCase();
  const pinnedNames = w.dockApps.map((n) => n.toLowerCase());
  const hits = q ? apps.filter((a) => a.name.toLowerCase().includes(q) && !pinnedNames.includes(a.name.toLowerCase())).slice(0, 5) : [];
  return (
    <div className="hub-col">
      <div className="hub-wrap">
        {w.dockApps.map((name) => (
          <Chip key={name} on label={`${name}  ×`} title={t.dockRemove} onClick={() => setW({ dockApps: w.dockApps.filter((n) => n !== name) })} />
        ))}
      </div>
      <div className="hub-row">
        <input
          className="hub-input"
          value={query}
          placeholder={t.dockAdd}
          onFocus={() => {
            if (apps.length === 0) getLauncherApps().then(setApps).catch(ignore);
          }}
          onClick={stop}
          onChange={(e) => setQuery(e.target.value)}
        />
        {hits.map((a) => (
          <Chip
            key={a.key}
            on={false}
            label={`+ ${a.name}`}
            onClick={() => {
              setW({ dockApps: [...w.dockApps, a.name] });
              setQuery("");
            }}
          />
        ))}
      </div>
      <span className="hub-note">{t.dockAppsHint}</span>
    </div>
  );
}

function Chip({ on, label, onClick, title }: { on: boolean; label: string; onClick: () => void; title?: string }) {
  return (
    <motion.button
      className={`hub-chip ${on ? "hub-chip--on" : ""}`}
      aria-pressed={on}
      title={title}
      whileTap={{ scale: 0.94 }}
      transition={spring}
      onClick={(e) => {
        stop(e);
        onClick();
      }}
    >
      <span className="hub-dot" />
      {label}
    </motion.button>
  );
}

/** The tabs, in the island's order: arrows move one, a click hides or shows it. */
function Tabs() {
  const messages = useT();
  const t = messages.hub;
  const tabs = useSettings().tabs;
  const defs = orderTabs(tabs.order).filter((d) => d.id !== "home" && d.id !== "hub");
  const order = defs.map((d) => d.id as string);
  const save = (patch: Partial<Settings["tabs"]>) => updateSettings((s) => ({ ...s, tabs: { ...s.tabs, ...patch } })).catch(ignore);
  return (
    <div className="hub-tabs">
      {defs.map((d) => {
        const face = tabFace(d.id, messages.tabs, false);
        const hidden = tabs.hidden.includes(d.id);
        return (
          <motion.div key={d.id} layout transition={spring} className={`hub-tab ${hidden ? "hub-tab--hidden" : ""}`}>
            <button className="hub-arrow" aria-label={t.moveLeft} onClick={(e) => (stop(e), save({ order: moved(order, d.id, -1) }))}>
              ‹
            </button>
            <button
              className="hub-tab-face"
              title={hidden ? t.showTab : t.hideTab}
              onClick={(e) => (stop(e), save({ hidden: hidden ? tabs.hidden.filter((x) => x !== d.id) : [...tabs.hidden, d.id] }))}
            >
              {face.icon}
              <span>{face.label}</span>
            </button>
            <button className="hub-arrow" aria-label={t.moveRight} onClick={(e) => (stop(e), save({ order: moved(order, d.id, 1) }))}>
              ›
            </button>
          </motion.div>
        );
      })}
    </div>
  );
}

function Deck() {
  const t = useT().hub;
  const [link, setLink] = useState<PhoneLink | null>(null);
  const [error, setError] = useState<string | null>(null);
  if (!link)
    return (
      <div className="hub-row">
        <button
          className="hub-button"
          onClick={(e) => {
            stop(e);
            setError(null);
            startDeck().then(setLink).catch((x) => setError(String(x)));
          }}
        >
          {t.deckShow}
        </button>
        <span className="hub-note">{error ?? t.deckHint}</span>
      </div>
    );
  return (
    <motion.div className="hub-qr-row" initial={{ opacity: 0, y: 6 }} animate={{ opacity: 1, y: 0 }} transition={spring}>
      <svg className="hub-qr" viewBox={`-2 -2 ${link.qrSize + 4} ${link.qrSize + 4}`} role="img" aria-label="QR code">
        <rect x="-2" y="-2" width={link.qrSize + 4} height={link.qrSize + 4} fill="#fff" />
        <path d={link.qrPath} fill="#000" />
      </svg>
      <div className="hub-col">
        <span className="hub-note">{t.deckScan}</span>
        <button
          className="hub-button"
          onClick={(e) => {
            stop(e);
            stopDeck().catch(ignore);
            setLink(null);
          }}
        >
          {t.deckStop}
        </button>
      </div>
    </motion.div>
  );
}

function Weather({ w }: { w: W }) {
  const t = useT().hub;
  const [query, setQuery] = useState("");
  const [places, setPlaces] = useState<Place[]>([]);
  const search = () => {
    if (query.trim()) findPlaces(query.trim()).then(setPlaces).catch(() => setPlaces([]));
  };
  return (
    <>
      <div className="hub-row">
        <input
          className="hub-input"
          value={query}
          placeholder={w.city ? `${w.city.name} · ${t.cityChange}` : t.cityPlaceholder}
          onClick={stop}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && search()}
        />
        <select
          className="hub-input hub-select"
          value=""
          onClick={stop}
          onChange={(e) => {
            const z = e.target.value;
            if (z && !w.clocks.includes(z)) setW({ clocks: [...w.clocks, z].slice(-3) });
          }}
        >
          <option value="">{t.addClock}</option>
          {ZONES.map((z) => (
            <option key={z} value={z}>
              {z.split("/")[1].replace(/_/g, " ")}
            </option>
          ))}
        </select>
      </div>
      {places.length > 0 && (
        <div className="hub-wrap">
          {places.map((p) => (
            <button
              key={`${p.lat},${p.lon}`}
              className="hub-tag"
              onClick={(e) => {
                stop(e);
                setW({ city: { name: p.name, lat: p.lat, lon: p.lon } });
                setPlaces([]);
                setQuery("");
              }}
            >
              {p.name}, {p.country}
            </button>
          ))}
        </div>
      )}
      {w.clocks.length > 0 && (
        <div className="hub-wrap">
          {w.clocks.map((z) => (
            <button
              key={z}
              className="hub-tag"
              title={t.remove}
              onClick={(e) => {
                stop(e);
                setW({ clocks: w.clocks.filter((x) => x !== z) });
              }}
            >
              🕒 {z.split("/")[1].replace(/_/g, " ")} ✕
            </button>
          ))}
        </div>
      )}
    </>
  );
}

function Sites({ w }: { w: W }) {
  const t = useT().hub;
  const [url, setUrl] = useState("");
  const add = () => {
    const clean = url.trim();
    if (!clean || w.sites.length >= 8) return;
    const full = /^https?:\/\//i.test(clean) ? clean : `https://${clean}`;
    setW({ sites: [...w.sites.filter((x) => x.url !== full), { name: "", url: full }] });
    setUrl("");
  };
  return (
    <>
      <div className="hub-row">
        <input className="hub-input" value={url} placeholder={t.sitePlaceholder} onClick={stop} onChange={(e) => setUrl(e.target.value)} onKeyDown={(e) => e.key === "Enter" && add()} />
        <input
          className="hub-input hub-narrow"
          defaultValue={w.twitch}
          placeholder={t.twitch}
          onClick={stop}
          onBlur={(e) => setW({ twitch: e.target.value.trim().slice(0, 120) })}
        />
      </div>
      {w.sites.length > 0 && (
        <div className="hub-wrap">
          {w.sites.map((s) => (
            <button
              key={s.url}
              className="hub-tag"
              title={t.remove}
              onClick={(e) => {
                stop(e);
                setW({ sites: w.sites.filter((x) => x.url !== s.url) });
              }}
            >
              🌐 {s.name || s.url.replace(/^https?:\/\/(www\.)?/, "").split("/")[0]} ✕
            </button>
          ))}
        </div>
      )}
    </>
  );
}

export function HubView() {
  const t = useT().hub;
  const settings = useSettings();
  const g = settings.general;
  const w = settings.widgets;
  const [error, setError] = useState<string | null>(null);

  const chooseWallpaper = async () => {
    setError(null);
    const path = await open({ multiple: false, directory: false, filters: [{ name: "Video", extensions: ["mp4", "webm", "mov"] }] }).catch(() => null);
    if (typeof path !== "string") return;
    setWallpaper(path)
      .then(() => setW({ wallpaper: path }))
      .catch((x) => setError(String(x)));
  };

  return (
    <div className="hub" onWheel={stop}>
      <Section title={t.look}>
        <div className="hub-row">
          <div className="hub-swatches" role="radiogroup">
            {THEMES.map((th) => (
              <motion.button
                key={th.id}
                role="radio"
                aria-checked={g.theme === th.id}
                className={`hub-swatch ${g.theme === th.id ? "hub-swatch--on" : ""}`}
                style={{ background: th.swatch }}
                title={t.themes[th.id]}
                whileHover={{ scale: 1.12 }}
                whileTap={{ scale: 0.9 }}
                transition={spring}
                onClick={(e) => {
                  stop(e);
                  setG({ theme: th.id });
                }}
              />
            ))}
          </div>
          <span className="hub-note">{t.themes[g.theme]}</span>
          <div className="hub-seg">
            {(["left", "center", "right"] as const).map((p) => (
              <button
                key={p}
                className={`hub-seg-item ${g.position === p ? "hub-seg-item--on" : ""}`}
                onClick={(e) => {
                  stop(e);
                  setG({ position: p });
                }}
              >
                {g.position === p && <motion.span layoutId="hub-seg" className="hub-seg-bg" transition={spring} />}
                <span className="hub-seg-label">{t.positions[p]}</span>
              </button>
            ))}
          </div>
        </div>
      </Section>

      <Section title={t.tabs}>
        <Tabs />
      </Section>

      <Section title={t.features}>
        <div className="hub-wrap">
          <Chip on={g.gameStrip} label={t.gameStrip} title={t.gameStripHint} onClick={() => setG({ gameStrip: !g.gameStrip })} />
          <Chip
            on={w.dock}
            label={t.dock}
            onClick={() => {
              setW({ dock: !w.dock });
              setDock(!w.dock, w.hideTaskbar).catch(ignore);
            }}
          />
          <Chip
            on={w.hideTaskbar}
            label={t.hideTaskbar}
            onClick={() => {
              setW({ hideTaskbar: !w.hideTaskbar });
              if (w.dock) setDock(true, !w.hideTaskbar).catch(ignore);
            }}
          />
          {w.dock && (
            <div className="hub-seg">
              {(["black", "graphite", "glass"] as const).map((d) => (
                <button
                  key={d}
                  className={`hub-seg-item ${w.dockTheme === d ? "hub-seg-item--on" : ""}`}
                  onClick={(e) => {
                    stop(e);
                    setW({ dockTheme: d });
                  }}
                >
                  {w.dockTheme === d && <motion.span layoutId="hub-dock-seg" className="hub-seg-bg" transition={spring} />}
                  <span className="hub-seg-label">{t.dockLooks[d]}</span>
                </button>
              ))}
            </div>
          )}
          <Chip on={settings.peeks.mic} label={t.micKey} onClick={() => updateSettings((s) => ({ ...s, peeks: { ...s.peeks, mic: !s.peeks.mic } })).catch(ignore)} />
          <Chip on={w.obs.enabled} label={t.obs} title={t.obsHint} onClick={() => setW({ obs: { ...w.obs, enabled: !w.obs.enabled } })} />
        </div>
      </Section>

      {w.dock && (
        <Section title={t.dockApps}>
          <DockApps w={w} />
        </Section>
      )}

      <Section title={t.desk}>
        <div className="hub-wrap">
          <Chip on={!w.deskHidden && w.desk.length > 0} label={w.deskHidden ? t.deskShow : t.deskOn} onClick={() => setW({ deskHidden: !w.deskHidden })} />
          {DESK_KINDS.map((kind) => {
            const on = w.desk.some((d) => d.kind === kind);
            return (
              <Chip
                key={kind}
                on={on}
                label={t.deskKinds[kind]}
                onClick={() =>
                  setW(on ? { desk: w.desk.filter((d) => d.kind !== kind) } : { desk: [...w.desk, { id: `${kind}${Date.now().toString(36)}`, kind }], deskHidden: false })
                }
              />
            );
          })}
        </div>
        <span className="hub-note">{t.deskHint}</span>
      </Section>

      <Section title={t.wallpaper}>
        <div className="hub-row">
          <button
            className="hub-button"
            onClick={(e) => {
              stop(e);
              void chooseWallpaper();
            }}
          >
            {w.wallpaper ? t.wallpaperChange : t.wallpaperChoose}
          </button>
          {w.wallpaper && (
            <button
              className="hub-button"
              onClick={(e) => {
                stop(e);
                setWallpaper("")
                  .then(() => setW({ wallpaper: "" }))
                  .catch(ignore);
              }}
            >
              {t.remove}
            </button>
          )}
          <span className="hub-note">{error ?? (w.wallpaper ? w.wallpaper.split(/[\\/]/).pop() : t.wallpaperHint)}</span>
        </div>
      </Section>

      <Section title={t.browser}>
        <div className="hub-row">
          <button
            className="hub-button"
            onClick={(e) => {
              stop(e);
              invoke("bridge_open_extension").catch(ignore);
            }}
          >
            {t.browserOpen}
          </button>
          <span className="hub-note">{t.browserHint}</span>
        </div>
      </Section>

      <Section title={t.deck}>
        <Deck />
      </Section>

      <Section title={t.web}>
        <Sites w={w} />
      </Section>

      <Section title={t.weather}>
        <Weather w={w} />
      </Section>
    </div>
  );
}

export const HUB_SIZE: [number, number, number] = [560, 330, 28];
