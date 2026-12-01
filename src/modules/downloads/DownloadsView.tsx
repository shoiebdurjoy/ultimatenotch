/**
 * The Downloads tab: paste a file's link, or a page's to find its video
 * and audio, and it downloads over many connections at once. Each row
 * shows the progress, speed, time left and connections, with pause,
 * resume, open and remove.
 */
import { useEffect, useState, useSyncExternalStore } from "react";
import { AnimatePresence, motion } from "motion/react";
import * as dl from "../../ipc/downloads";
import type { DownloadItem, FoundMedia } from "../../ipc/downloads";
import { useT } from "../../i18n";
import "./downloads.css";

const spring = { type: "spring", stiffness: 480, damping: 36 } as const;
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
  const pct = item.size ? Math.min(100, (item.done / item.size) * 100) : item.state === "done" ? 100 : 0;
  const left = item.hls || !item.size ? 0 : item.size - item.done;
  const time = item.state === "running" ? dl.eta(left, item.speed) : null;
  const status =
    item.state === "running"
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
    <motion.div layout className={`dl-row dl-row--${item.state}`} initial={{ opacity: 0, y: -6 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, x: 20 }} transition={spring}>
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
          <button className="dl-btn" title={t.remove} onClick={act(() => dl.removeDownload(item.id, false))}>
            ✕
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

export function DownloadsView() {
  const t = useT().downloads;
  const list = useDownloads();
  const [url, setUrl] = useState("");
  const [busy, setBusy] = useState(false);
  const [found, setFound] = useState<FoundMedia[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [connections, setConnections] = useState(8);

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
      </div>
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
        {list.length === 0 && !found && <div className="dl-empty">{t.empty}</div>}
        <AnimatePresence initial={false}>
          {list.map((item) => (
            <Row key={item.id} item={item} />
          ))}
        </AnimatePresence>
      </div>
    </div>
  );
}

export const DOWNLOADS_SIZE: [number, number, number] = [540, 300, 28];
