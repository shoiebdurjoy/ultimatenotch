/**
 * Liquid glass: Windows draws the blur in a layer of its own under the
 * island, shaped like it. This sends the island's shape whenever it changes
 * (every frame of an animation, never at rest), so the blur follows the
 * island exactly and never shows outside it.
 */
import { useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";

export function useGlassShape(on: boolean, selector: string, hidden = false): void {
  useEffect(() => {
    const send = (x: number, y: number, width: number, height: number, radius: number) =>
      invoke("glass_shape", { x, y, width, height, radius }).catch(() => {});
    if (!on || hidden) {
      send(0, 0, 0, 0, 0);
      return;
    }
    let frame = 0;
    let last = "";
    const measure = () => {
      frame = 0;
      const el = document.querySelector<HTMLElement>(selector);
      if (!el) return;
      const r = el.getBoundingClientRect();
      const radius = parseFloat(getComputedStyle(el).borderBottomLeftRadius) || 0;
      const key = `${r.x},${r.y},${r.width},${r.height},${radius}`;
      if (key === last) return;
      last = key;
      send(r.x, r.y, r.width, r.height, radius);
    };
    const schedule = () => {
      if (!frame) frame = requestAnimationFrame(measure);
    };
    const observer = new ResizeObserver(schedule);
    let watched = false;
    const watch = () => {
      const el = document.querySelector<HTMLElement>(selector);
      if (el && !watched) {
        observer.observe(el);
        watched = true;
      }
      return watched;
    };
    // The element may mount a moment later.
    const retry = window.setInterval(() => {
      if (watch()) window.clearInterval(retry);
    }, 200);
    watch();
    window.addEventListener("resize", schedule);
    schedule();
    // The island also slides (rising in, hiding up): a light check while
    // that settles after a change, then nothing.
    // A cheap check four times a second (one measure, no message unless
    // the shape changed): the glass never stays at an old size.
    const settle = window.setInterval(schedule, 250);
    const stopSettle = 0;
    return () => {
      observer.disconnect();
      window.clearInterval(retry);
      window.clearInterval(settle);
      window.clearTimeout(stopSettle);
      window.removeEventListener("resize", schedule);
      cancelAnimationFrame(frame);
    };
  }, [on, selector, hidden]);
}
