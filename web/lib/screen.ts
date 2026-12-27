"use client";

// The four screen shapes the layout is designed for. CSS handles almost everything through the
// `short:` / `tall:` variants (globals.css) and `max-md:`; JavaScript reads the shape only where it
// must: which way a splitter drags, and which saved size applies.

import { useSyncExternalStore } from "react";

export type ScreenShape =
  /** Landscape monitor or laptop: dock to the right of the chat. */
  | "wide"
  /** Monitor rotated to portrait: dock below the chat. */
  | "tall"
  /** Phone on its side (or any very low window): slim chrome, side-by-side. */
  | "short"
  /** Phone held upright: one column, drawers and sheets. */
  | "phone";

// Keep in step with the @custom-variant queries in app/globals.css.
export const SHAPE_QUERIES = {
  short: "(max-height: 520px) and (orientation: landscape)",
  phone: "(max-width: 767.98px)",
  tall: "(orientation: portrait) and (min-width: 768px)",
} as const;

/** The shape for a set of query results; `short` wins over `phone` (a phone on its side is short). */
export function shapeFrom(matches: (query: string) => boolean): ScreenShape {
  if (matches(SHAPE_QUERIES.short)) return "short";
  if (matches(SHAPE_QUERIES.phone)) return "phone";
  if (matches(SHAPE_QUERIES.tall)) return "tall";
  return "wide";
}

function subscribe(onChange: () => void) {
  const lists = Object.values(SHAPE_QUERIES).map((q) => matchMedia(q));
  for (const l of lists) l.addEventListener("change", onChange);
  return () => {
    for (const l of lists) l.removeEventListener("change", onChange);
  };
}

const current = () => shapeFrom((q) => matchMedia(q).matches);

/** The current screen shape; re-renders when the window is resized or the device rotates. */
export function useScreenShape(): ScreenShape {
  return useSyncExternalStore(subscribe, current, () => "wide");
}

// A 262px sidebar beside the 280px dock would leave less than 420px for the conversation.
const compactSidebar = "(max-width: 991px) and (orientation: landscape)";
function subscribeSidebar(onChange: () => void) {
  const query = matchMedia(compactSidebar);
  query.addEventListener("change", onChange);
  return () => query.removeEventListener("change", onChange);
}

export function useCompactSidebar() {
  return useSyncExternalStore(subscribeSidebar, () => matchMedia(compactSidebar).matches, () => false);
}
