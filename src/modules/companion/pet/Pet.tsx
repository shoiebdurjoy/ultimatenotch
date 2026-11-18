import { useEffect, useMemo, useRef, useState } from "react";
import { FILLED_MOUTHS, MOUTHS, isPetKind, rig, themeVars, type Mouth } from "./rig";
import "./pet.css";

/** What the pet is living through; each has its own animation and face. */
export type PetMood =
  | "idle" | "music" | "working" | "attention" | "done" | "break" | "hungry" | "focus" | "reminder"
  | "sleep" | "clean" | "morning" | "weekly" | "pet" | "strict" | "sad" | "cool";

/** Little things it does on its own while nothing else happens. */
export const TRICKS = ["look", "look", "tilt", "wiggle", "hop", "yawn", "sneeze", "dance", "chase", "trip", "peek", "wink", "blep", "shades", "bone"] as const;
export type Trick = (typeof TRICKS)[number];

const FACE: Record<PetMood, { mouth: Mouth; xp?: string }> = {
  idle: { mouth: "smile" },
  music: { mouth: "open", xp: "xp-happy" },
  working: { mouth: "flat" },
  attention: { mouth: "o" },
  done: { mouth: "grin", xp: "xp-star" },
  break: { mouth: "open", xp: "xp-happy" },
  hungry: { mouth: "wavy" },
  focus: { mouth: "flat", xp: "xp-calm" },
  reminder: { mouth: "open" },
  sleep: { mouth: "smile", xp: "xp-sleep" },
  clean: { mouth: "smile", xp: "xp-happy" },
  morning: { mouth: "o" },
  weekly: { mouth: "grin", xp: "xp-star" },
  pet: { mouth: "tongue", xp: "xp-heart" },
  strict: { mouth: "frown", xp: "xp-angry" },
  sad: { mouth: "frown" },
  cool: { mouth: "smile" },
};
const TRICK_FACE: Partial<Record<Trick, string>> = { trip: "xp-dizzy", dance: "xp-happy", chase: "xp-happy", sneeze: "xp-sleep" };
const TRICK_MS = 2100;

interface PetProps {
  kind: string;
  theme: string;
  mood: PetMood;
  /** Blinks, does tricks, follows the pointer. Off: still a drawing with its mood. */
  alive?: boolean;
  /** Reduced motion: no animation at all. */
  still?: boolean;
  /** The view box: the full scene, or tight around the pet for small sizes. */
  frame?: "full" | "tight";
  className?: string;
  label?: string;
  onClick?: (e: React.MouseEvent) => void;
  /** Told of each trick, to say something about it. */
  onTrick?: (trick: Trick) => void;
  /** A trick asked for now (a new `at` replays it). */
  cue?: { trick: Trick; at: number } | null;
  /** How often it does tricks on its own. */
  tempo?: "calm" | "normal" | "lively";
}

/** Seconds between tricks: [shortest, spread]. */
const TEMPO = { calm: [12, 10], normal: [5, 6], lively: [2.5, 3] } as const;

/**
 * The companion's pet. Its drawing is built once per kind; mood, expression
 * and tricks are classes, so React re-renders only the <svg> element.
 */
export function Pet({ kind, theme, mood, alive = true, still = false, frame = "full", className = "", label, onClick, onTrick, cue, tempo = "normal" }: PetProps) {
  const svg = useRef<SVGSVGElement>(null);
  const safeKind = isPetKind(kind) ? kind : "pup";
  const markup = useMemo(() => rig(safeKind), [safeKind]);
  const [trick, setTrick] = useState<Trick | null>(null);
  const [blink, setBlink] = useState(false);
  const live = alive && !still;
  const tricky = live && (mood === "idle" || mood === "cool");
  const onTrickRef = useRef(onTrick);
  onTrickRef.current = onTrick;

  // The mouth is a path: swapped directly, not re-rendered.
  useEffect(() => {
    const mouth = svg.current?.querySelector(".mouth");
    if (!mouth) return;
    const m = FACE[mood].mouth === "smile" && safeKind === "kitty" ? "cat" : FACE[mood].mouth;
    mouth.setAttribute("d", MOUTHS[m]);
    mouth.setAttribute("fill-opacity", FILLED_MOUTHS.includes(m) ? "1" : "0");
  }, [mood, markup, safeKind]);

  // A trick asked for: shown at once, whatever the mood.
  useEffect(() => {
    if (!cue || still) return;
    setTrick(cue.trick);
    const timer = setTimeout(() => setTrick(null), TRICK_MS);
    return () => clearTimeout(timer);
  }, [cue, still]);

  // Blinking: now and then, sometimes twice.
  useEffect(() => {
    if (!live || mood === "sleep") return;
    const timers: ReturnType<typeof setTimeout>[] = [];
    const once = (delay: number) => {
      timers.push(setTimeout(() => setBlink(true), delay));
      timers.push(setTimeout(() => setBlink(false), delay + 180));
    };
    const loop = () => {
      const wait = 2000 + Math.random() * 4000;
      once(wait);
      if (Math.random() < 0.25) once(wait + 300);
      timers.push(setTimeout(loop, wait + 400));
    };
    loop();
    return () => timers.forEach(clearTimeout);
  }, [live, mood]);

  // Tricks, one at a time, while nothing else is going on.
  useEffect(() => {
    if (!tricky) return;
    const timers: ReturnType<typeof setTimeout>[] = [];
    const loop = () => {
      timers.push(
        setTimeout(() => {
          const t = TRICKS[Math.floor(Math.random() * TRICKS.length)];
          setTrick(t);
          onTrickRef.current?.(t);
          timers.push(setTimeout(() => setTrick(null), TRICK_MS));
          loop();
        }, (TEMPO[tempo][0] + Math.random() * TEMPO[tempo][1]) * 1000),
      );
    };
    loop();
    return () => {
      timers.forEach(clearTimeout);
      // Leaving idle ends a random trick; a trick asked for (cue) is left alone.
      setTrick(null);
    };
  }, [tricky, tempo]);

  // Its eyes follow the pointer while it is over the island.
  useEffect(() => {
    if (!live) return;
    const move = (e: PointerEvent) => {
      const el = svg.current;
      const eyes = el?.querySelector<SVGGElement>(".eyes");
      if (!el || !eyes) return;
      const r = el.getBoundingClientRect();
      const dx = e.clientX - (r.left + r.width / 2);
      const dy = e.clientY - (r.top + r.height / 2);
      const d = Math.hypot(dx, dy) || 1;
      const k = Math.min(1, d / 240);
      eyes.style.transform = `translate(${((dx / d) * 5 * k).toFixed(2)}px, ${((dy / d) * 4 * k).toFixed(2)}px)`;
    };
    window.addEventListener("pointermove", move);
    return () => window.removeEventListener("pointermove", move);
  }, [live]);

  const xp = (trick && TRICK_FACE[trick]) || FACE[mood].xp || "";
  const classes = ["pet", `m-${mood}`, xp, trick ? `t-${trick}` : "", blink ? "blink" : "", still ? "still" : "", className].filter(Boolean).join(" ");
  return (
    <svg
      ref={svg}
      className={classes}
      data-kind={safeKind}
      viewBox={frame === "tight" ? "30 26 140 160" : "0 0 200 200"}
      style={themeVars(theme) as React.CSSProperties}
      role={label ? "img" : undefined}
      aria-label={label}
      aria-hidden={label ? undefined : true}
      onClick={onClick}
      dangerouslySetInnerHTML={{ __html: markup }}
    />
  );
}
