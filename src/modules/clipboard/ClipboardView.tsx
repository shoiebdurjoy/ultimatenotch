import { useEffect, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import * as clip from "../../ipc/clipboard";
import type { ClipItem } from "../../ipc/clipboard";
import { CloseIcon } from "../shelf/icons";
import { ordered, timeAgo } from "./format";
import { CheckIcon, ClipboardIcon, FilesIcon, LinkIcon, PinIcon } from "./icons";
import { useClipboard } from "./store";
import { useT } from "../../i18n";
import "./clipboard.css";

const ignore = () => {};

/** How long a card says "Copié" after a click. */
const COPIED_MS = 1100;

/** The time, refreshed every half minute for "il y a 2 min". */
function useNow(): number {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 30_000);
    return () => clearInterval(timer);
  }, []);
  return now;
}

function Body({ item }: { item: ClipItem }) {
  if (item.kind === "image" && item.thumbnail) {
    return <img className="clip-image" src={item.thumbnail} alt={item.preview} draggable={false} />;
  }
  if (item.kind === "link") {
    return (
      <div className="clip-link">
        <span className="clip-host">
          <LinkIcon size={12} />
          {item.host}
        </span>
        <span className="clip-url">{item.preview}</span>
      </div>
    );
  }
  if (item.kind === "files") {
    return (
      <div className="clip-link">
        <span className="clip-host">
          <FilesIcon size={13} />
        </span>
        <span className="clip-url">{item.preview}</span>
      </div>
    );
  }
  return <p className="clip-text">{item.preview}</p>;
}

type Filter = "all" | "pinned" | "link" | "image" | "files";

/** Whether an item shows under a filter. */
export function shownUnder(item: ClipItem, filter: Filter): boolean {
  return filter === "all" || (filter === "pinned" ? item.pinned : item.kind === filter);
}

function Card({ item, now }: { item: ClipItem; now: number }) {
  const messages = useT();
  const t = messages.clipboard;
  const [copied, setCopied] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);

  const stop = (e: React.SyntheticEvent) => e.stopPropagation();

  return (
    <motion.div
      layout
      className={`clip-card ${item.pinned ? "clip-card--pinned" : ""}`}
      initial={{ opacity: 0, scale: 0.85 }}
      animate={{ opacity: 1, scale: 1 }}
      exit={{ opacity: 0, scale: 0.85 }}
      transition={{ type: "spring", stiffness: 420, damping: 32 }}
      title={item.kind === "image" ? item.preview : undefined}
      onClick={(e) => {
        e.stopPropagation();
        clip
          .copyItem(item.id)
          .then(() => {
            setCopied(true);
            clearTimeout(timer.current);
            timer.current = setTimeout(() => setCopied(false), COPIED_MS);
          })
          .catch(ignore);
      }}
    >
      <div className="clip-body">
        <Body item={item} />
      </div>
      <div className="clip-foot">
        {item.pinned && <PinIcon size={10} filled />}
        <span>{item.kind === "image" ? item.preview : timeAgo(item.copiedAt, now, messages.time)}</span>
      </div>
      <div className="clip-actions">
        <button
          aria-label={item.pinned ? t.unpin : t.pin}
          className={item.pinned ? "clip-action--on" : ""}
          onPointerDown={stop}
          onClick={(e) => {
            stop(e);
            clip.pinItem(item.id, !item.pinned).catch(ignore);
          }}
        >
          <PinIcon size={11} filled={item.pinned} />
        </button>
        <button
          aria-label={t.remove}
          onPointerDown={stop}
          onClick={(e) => {
            stop(e);
            clip.removeClip(item.id).catch(ignore);
          }}
        >
          <CloseIcon size={9} />
        </button>
      </div>
      <AnimatePresence>
        {copied && (
          <motion.div
            className="clip-copied"
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.15 }}
          >
            <CheckIcon size={16} />
            {t.copied}
          </motion.div>
        )}
      </AnimatePresence>
    </motion.div>
  );
}

/** The Clipboard tab: what was copied during this session, plus send text to phone. */
export function ClipboardView() {
  const t = useT().clipboard;
  const all = ordered(useClipboard());
  const now = useNow();
  const row = useRef<HTMLDivElement>(null);
  const [filter, setFilter] = useState<Filter>("all");
  const [draft, setDraft] = useState("");
  const [sent, setSent] = useState(false);
  // Only the filters that would show something; "all" always.
  const filters = (["all", "pinned", "link", "image", "files"] as const).filter((f) => f === "all" || all.some((i) => shownUnder(i, f)));
  const active = filters.includes(filter) ? filter : "all";
  const items = all.filter((i) => shownUnder(i, active));

  const sendDraft = () => {
    const text = draft.trim();
    if (!text) return;
    setDraft("");
    clip
      .addClipText(text)
      .then(() => {
        setSent(true);
        setTimeout(() => setSent(false), 1200);
      })
      .catch(ignore);
  };

  const compose = (
    <div className="clip-compose" onClick={(e) => e.stopPropagation()}>
      <input
        className="clip-input"
        value={draft}
        placeholder="Type text or link to copy & send to phone…"
        onChange={(e) => setDraft(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            sendDraft();
          }
        }}
      />
      <button className="clip-send" disabled={!draft.trim()} onClick={sendDraft}>
        {sent ? "Sent ✓" : "Send"}
      </button>
    </div>
  );

  if (all.length === 0) {
    return (
      <div className="clip">
        {compose}
        <div className="clip-empty">
          <ClipboardIcon size={22} />
          <span>{t.empty}</span>
        </div>
      </div>
    );
  }

  const unpinned = all.some((i) => !i.pinned);
  return (
    <div className="clip">
      {compose}
      <div className="clip-head">
        <div className="clip-filters" role="tablist" title={t.count(all.length)}>
          {filters.map((f) => (
            <button
              key={f}
              role="tab"
              aria-selected={f === active}
              className={`clip-filter ${f === active ? "clip-filter--on" : ""}`}
              onClick={(e) => {
                e.stopPropagation();
                setFilter(f);
              }}
            >
              {f === active && <motion.span layoutId="clip-filter-bg" className="clip-filter-bg" transition={{ type: "spring", stiffness: 520, damping: 38 }} />}
              <span className="clip-filter-label">{t.filters[f]}</span>
            </button>
          ))}
        </div>
        {unpinned && (
          <button
            className="clip-clear"
            title={t.pinnedStay}
            onClick={(e) => {
              e.stopPropagation();
              clip.clearClipboard().catch(ignore);
            }}
          >
            {t.clear}
          </button>
        )}
      </div>
      <div
        ref={row}
        className="clip-row"
        // A mouse wheel scrolls the row sideways.
        onWheel={(e) => {
          if (row.current && Math.abs(e.deltaY) > Math.abs(e.deltaX)) row.current.scrollLeft += e.deltaY;
        }}
      >
        <AnimatePresence initial={false}>
          {items.map((item) => (
            <Card key={item.id} item={item} now={now} />
          ))}
        </AnimatePresence>
      </div>
    </div>
  );
}
