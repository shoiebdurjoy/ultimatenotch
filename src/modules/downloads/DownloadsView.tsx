/**
 * The Downloads tab: paste a file's link, or a page's to find its video
 * and audio, and it downloads over many connections at once. Each row
 * shows the progress, speed, time left and connections, with pause,
 * resume, open and remove. A new download first shows a confirmation card
 * (name, size, folder, category: Start / Later / Cancel), like IDM; the gear
 * sets the download folder and whether files are sorted into category folders.
 */
import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { open as pickFolder } from "@tauri-apps/plugin-dialog";
import { AnimatePresence, motion } from "motion/react";
import * as dl from "../../ipc/downloads";
import type { DownloadItem, FoundMedia } from "../../ipc/downloads";
import { useT } from "../../i18n";
import "./downloads.css";

const spring = { type: "spring", stiffness: 480, damping: 36 } as const;
/** Kept free beyond the file, as the app checks (64 MB). */
const SPACE_MARGIN = 64 * 1024 * 1024;
const stop = (e: React.SyntheticEvent) => e.stopPropagation();
const ignore = () => {};

let items: DownloadItem[] = [];
const listeners = new Set<() => void>();
let started = false;
function startStore() {
  if (started) return;
  started = true;
  const set = (next: DownloadItem[]) => {
    items = next;
    for (const l of listeners) l();
  };
  dl.getDownloads().then(set).catch(ignore);
  dl.onDownloads(set).catch(ignore);
}

export function useDownloads(): DownloadItem[] {
  return useSyncExternalStore(
    (l) => {
      startStore();
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => items,
  );
}

/** Whether a link points at a page (to search) rather than a file. */
export function looksLikePage(url: string): boolean {
  const path = url.split(/[?#]/)[0].toLowerCase();
  const last = path.split("/").pop() ?? "";
  return !/\.[a-z0-9]{2,5}$/.test(last) || /\.(html?|php|aspx?)$/.test(last);
}

function Row({ item }: { item: DownloadItem }) {
  const t = useT().downloads;
  const [arm, setArm] = useState(false);
  useEffect(() => {
    if (!arm) return;
    const timer = setTimeout(() => setArm(false), 3000);
    return () => clearTimeout(timer);
  }, [arm]);
  const pct = item.size ? Math.min(100, (item.done / item.size) * 100) : item.state === "done" ? 100 : 0;
  const left = item.hls || !item.size ? 0 : item.size - item.done;
  // Below 1 KB/s a time left means nothing ("153980 h"): say why instead.
  const stalled = item.state === "running" && item.speed < 1024;
  const time = item.state === "running" && !stalled ? dl.eta(left, item.speed) : null;
  const status =
    stalled && item.note
      ? item.note
      : stalled
        ? t.connecting
        : item.state === "running"
      ? [`${dl.bytes(item.speed)}/s`, time && `${time} ${t.left}`, `${item.connections}×`].filter(Boolean).join(" · ")
      : item.state === "failed"
        ? (item.error ?? t.states.failed)
        : t.states[item.state];
  const amount = item.hls ? `${item.done}/${item.size ?? "?"} ${t.parts}` : item.size ? `${dl.bytes(item.done)} / ${dl.bytes(item.size)}` : dl.bytes(item.done);
  const act = (fn: () => Promise<void>) => (e: React.MouseEvent) => {
    stop(e);
    fn().catch(ignore);
  };
  return (
    <motion.div layout className={`dl-row dl-row--${item.state}${stalled ? " dl-row--stalled" : ""}`} initial={{ opacity: 0, y: -6 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, x: 20 }} transition={spring}>
      <div className="dl-top">
        <span className="dl-name" title={item.url}>
          {item.name}
        </span>
        <div className="dl-actions">
          {(item.state === "running" || item.state === "queued") && (
            <button className="dl-btn" title={t.pause} onClick={act(() => dl.pauseDownload(item.id))}>
              ⏸
            </button>
          )}
          {(item.state === "paused" || item.state === "failed") && (
            <button className="dl-btn" title={t.resume} onClick={act(() => dl.resumeDownload(item.id))}>
              ▶
            </button>
          )}
          {item.state === "done" && (
            <button className="dl-btn" title={t.show} onClick={act(() => dl.revealDownload(item.id))}>
              📂
            </button>
          )}
          <button
            className={`dl-btn${arm ? " dl-btn--danger" : ""}`}
            title={item.state === "done" ? t.remove : t.removeUnfinished}
            onClick={(e) => {
              stop(e);
              // An unfinished download loses what it fetched: a second click confirms.
              if (item.state !== "done" && !arm) {
                setArm(true);
                return;
              }
              dl.removeDownload(item.id, false).catch(ignore);
            }}
          >
            {arm ? t.removeSure : "✕"}
          </button>
        </div>
      </div>
      <div className="dl-track">
        <motion.div className="dl-fill" animate={{ scaleX: pct / 100 }} transition={{ type: "spring", stiffness: 120, damping: 24 }} />
      </div>
      <div className="dl-meta">
        <span>{amount}</span>
        <span className="dl-status">{status}</span>
      </div>
    </motion.div>
  );
}

/** The IDM-style confirmation for a download that waits for the user. */
function ConfirmCard({ item }: { item: DownloadItem }) {
  const c = useT().downloads.confirm;
  const [name, setName] = useState(item.name);
  const [folder, setFolder] = useState(dl.folderOf(item.path));
  const [folderEdited, setFolderEdited] = useState(false);
  const [category, setCategory] = useState(item.category || "General");
  const [free, setFree] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let live = true;
    const timer = setTimeout(() => {
      dl.freeSpace(folder)
        .then((n) => live && setFree(n))
        .catch(() => live && setFree(null));
    }, 300);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [folder]);

  const noRoom = item.size != null && free != null && item.size + SPACE_MARGIN > free;
  const latestCategory = useRef(category);
  const changeCategory = (next: string) => {
    setCategory(next);
    latestCategory.current = next;
    if (folderEdited) return;
    dl.categoryFolder(next)
      .then((f) => {
        if (latestCategory.current === next) setFolder(f);
      })
      .catch(ignore);
  };
  const choose = (e: React.MouseEvent) => {
    stop(e);
    pickFolder({ directory: true, defaultPath: folder, title: c.choose })
      .then((picked) => {
        if (typeof picked === "string") {
          setFolder(picked);
          setFolderEdited(true);
        }
      })
      .catch(ignore);
  };
  const decide = (start: boolean) => (e: React.MouseEvent) => {
    stop(e);
    setBusy(true);
    setError(null);
    dl.confirmDownload(item.id, name.trim() || item.name, folder, category, start)
      .catch((x) => setError(String(x)))
      .finally(() => setBusy(false));
  };
  const cancel = (e: React.MouseEvent) => {
    stop(e);
    dl.removeDownload(item.id, false).catch(ignore);
  };

  return (
    <motion.div
      layout
      className="dl-confirm"
      initial={{ opacity: 0, y: -8, scale: 0.98 }}
      animate={{ opacity: 1, y: 0, scale: 1 }}
      exit={{ opacity: 0, scale: 0.97 }}
      transition={spring}
    >
      <div className="dl-confirm-head">
        <span className="dl-confirm-title">{c.title}</span>
        <span className="dl-confirm-size">
          {c.size} · {item.size != null ? dl.bytes(item.size) : c.unknownSize}
        </span>
      </div>
      <label className="dl-field">
        <span>{c.name}</span>
        <input className="dl-input" value={name} spellCheck={false} onClick={stop} onChange={(e) => setName(e.target.value)} />
      </label>
      <div className="dl-field-row">
        <label className="dl-field dl-field--grow">
          <span>{c.folder}</span>
          <div className="dl-folder">
            <input
              className="dl-input"
              value={folder}
              spellCheck={false}
              onClick={stop}
              onChange={(e) => {
                setFolder(e.target.value);
                setFolderEdited(true);
              }}
            />
            <button className="dl-btn dl-btn--pick" title={c.choose} onClick={choose}>
              …
            </button>
          </div>
        </label>
        <label className="dl-field">
          <span>{c.category}</span>
          <select className="dl-conn dl-cat" value={category} onClick={stop} onChange={(e) => changeCategory(e.target.value)}>
            {dl.CATEGORIES.map((k) => (
              <option key={k} value={k}>
                {c.categories[k] ?? k}
              </option>
            ))}
          </select>
        </label>
      </div>
      <div className={`dl-confirm-free${noRoom ? " dl-confirm-free--bad" : ""}`}>
        {noRoom ? c.noRoom : free != null ? c.free(dl.bytes(free)) : " "}
      </div>
      {error && <div className="dl-error">{error}</div>}
      <div className="dl-confirm-actions">
        <button className="dl-ghost" onClick={cancel}>
          {c.cancel}
        </button>
        <button className="dl-ghost" disabled={busy} onClick={decide(false)}>
          {c.later}
        </button>
        <motion.button className="dl-go" whileTap={{ scale: 0.94 }} disabled={busy || noRoom || !folder.trim()} onClick={decide(true)}>
          {c.start}
        </motion.button>
      </div>
    </motion.div>
  );
}

/** The gear: where downloads go, and whether to ask first. */
function SettingsPanel({ onClose }: { onClose: () => void }) {
  const c = useT().downloads.confirm;
  const [cfg, setCfg] = useState<dl.DownloadsConfig | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    dl.getDownloadsConfig()
      .then(setCfg)
      .catch((e) => setError(String(e)));
  }, []);
  const save = (next: dl.DownloadsConfig) => {
    setCfg(next);
    setError(null);
    dl.setDownloadsConfig(next).catch((e) => {
      setError(String(e));
      dl.getDownloadsConfig().then(setCfg).catch(ignore);
    });
  };
  if (!cfg) return error ? <div className="dl-error">{error}</div> : null;
  const choose = (e: React.MouseEvent) => {
    stop(e);
    pickFolder({ directory: true, defaultPath: cfg.folder, title: c.defaultFolder })
      .then((picked) => {
        if (typeof picked === "string") save({ ...cfg, folder: picked });
      })
      .catch(ignore);
  };
  return (
    <motion.div
      className="dl-confirm dl-settings"
      initial={{ opacity: 0, height: 0 }}
      animate={{ opacity: 1, height: "auto" }}
      exit={{ opacity: 0, height: 0 }}
      transition={spring}
    >
      <div className="dl-confirm-head">
        <span className="dl-confirm-title">{c.settings}</span>
        <button
          className="dl-btn"
          onClick={(e) => {
            stop(e);
            onClose();
          }}
        >
          ✕
        </button>
      </div>
      <label className="dl-field">
        <span>{c.defaultFolder}</span>
        <div className="dl-folder">
          <input className="dl-input" value={cfg.folder} readOnly onClick={choose} />
          <button className="dl-btn dl-btn--pick" title={c.choose} onClick={choose}>
            …
          </button>
        </div>
      </label>
      <label className="dl-check" onClick={stop}>
        <input type="checkbox" checked={cfg.ask} onChange={(e) => save({ ...cfg, ask: e.target.checked })} />
        {c.ask}
      </label>
      <label className="dl-check" onClick={stop}>
        <input type="checkbox" checked={cfg.categories} onChange={(e) => save({ ...cfg, categories: e.target.checked })} />
        {c.sort}
      </label>
      <label className="dl-check" onClick={stop}>
        <input type="checkbox" checked={cfg.links} onChange={(e) => save({ ...cfg, links: e.target.checked })} />
        {c.links}
      </label>
      <label className="dl-check" onClick={stop}>
        {c.limit}
        <select className="dl-conn dl-cat" value={cfg.limit} onChange={(e) => save({ ...cfg, limit: Number(e.target.value) })}>
          {dl.LIMITS.map((n) => (
            <option key={n} value={n}>
              {n ? `${dl.bytes(n)}/s` : c.noLimit}
            </option>
          ))}
        </select>
      </label>
      {error && <div className="dl-error">{error}</div>}
    </motion.div>
  );
}

export function DownloadsView() {
  const t = useT().downloads;
  const list = useDownloads();
  const [url, setUrl] = useState("");
  const [busy, setBusy] = useState(false);
  const [found, setFound] = useState<FoundMedia[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [connections, setConnections] = useState(8);
  const [settings, setSettings] = useState(false);
  const pending = list.filter((i) => i.state === "pending");
  const rows = list.filter((i) => i.state !== "pending");

  useEffect(() => setError(null), [url]);

  const go = () => {
    const link = url.trim();
    if (!/^https?:\/\//i.test(link)) {
      setError(t.badLink);
      return;
    }
    setBusy(true);
    setFound(null);
    const done = () => setBusy(false);
    if (looksLikePage(link)) {
      dl.findMedia(link)
        .then((media) => (media.length ? setFound(media) : setError(t.nothingFound)))
        .catch((e) => setError(String(e)))
        .finally(done);
    } else {
      dl.addDownload(link, connections)
        .then(() => setUrl(""))
        .catch((e) => setError(String(e)))
        .finally(done);
    }
  };

  return (
    <div className="dl" onWheel={stop}>
      <div className="dl-bar">
        <input
          className="dl-input"
          value={url}
          placeholder={t.placeholder}
          spellCheck={false}
          onClick={stop}
          onChange={(e) => setUrl(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && go()}
        />
        <select className="dl-conn" value={connections} title={t.connections} onClick={stop} onChange={(e) => setConnections(Number(e.target.value))}>
          {[1, 4, 8, 12, 16].map((n) => (
            <option key={n} value={n}>
              {n}×
            </option>
          ))}
        </select>
        <motion.button
          className="dl-go"
          whileTap={{ scale: 0.94 }}
          disabled={busy || !url.trim()}
          onClick={(e) => {
            stop(e);
            go();
          }}
        >
          {busy ? "…" : t.go}
        </motion.button>
        <button
          className={`dl-btn dl-btn--gear${settings ? " dl-btn--on" : ""}`}
          title={t.confirm.settings}
          onClick={(e) => {
            stop(e);
            setSettings((v) => !v);
          }}
        >
          ⚙
        </button>
      </div>
      <AnimatePresence>{settings && <SettingsPanel onClose={() => setSettings(false)} />}</AnimatePresence>
      <AnimatePresence initial={false}>
        {pending.map((item) => (
          <ConfirmCard key={item.id} item={item} />
        ))}
      </AnimatePresence>
      {error && <div className="dl-error">{error}</div>}

      <AnimatePresence>
        {found && (
          <motion.div className="dl-found" initial={{ opacity: 0, height: 0 }} animate={{ opacity: 1, height: "auto" }} exit={{ opacity: 0, height: 0 }} transition={spring}>
            <div className="dl-found-head">
              <span>{t.found(found.length)}</span>
              <button
                className="dl-btn"
                onClick={(e) => {
                  stop(e);
                  setFound(null);
                }}
              >
                ✕
              </button>
            </div>
            {found.map((m) => (
              <button
                key={m.url}
                className="dl-media"
                title={m.url}
                onClick={(e) => {
                  stop(e);
                  dl.addDownload(m.url, connections).catch((x) => setError(String(x)));
                }}
              >
                <span className={`dl-kind dl-kind--${m.kind}`}>{t.kinds[m.kind]}</span>
                <span className="dl-name">{m.name}</span>
                <span className="dl-plus">↓</span>
              </button>
            ))}
          </motion.div>
        )}
      </AnimatePresence>

      <div className="dl-list">
        {list.length === 0 && !found && !settings && <div className="dl-empty">{t.empty}</div>}
        <AnimatePresence initial={false}>
          {rows.map((item) => (
            <Row key={item.id} item={item} />
          ))}
        </AnimatePresence>
      </div>
    </div>
  );
}

export const DOWNLOADS_SIZE: [number, number, number] = [540, 300, 28];
