"use client";

// Layout choices, remembered per screen shape on this device: a rotated monitor keeps its own
// dock height while the laptop keeps its own dock width. Saved under one localStorage key.

import { create } from "zustand";
import { readStorage, writeStorage } from "@/lib/client-values";
import type { ScreenShape } from "@/lib/screen";

export interface ShapeLayout {
  /** Desktop sidebar: full list or a narrow rail (phones use a drawer either way). */
  sidebar: "full" | "rail";
  /** Session dock size in px: its width beside the chat, or its height below it. */
  dock: number;
  /** Whether the session panel (Changes, Context, …) is open in the dock. */
  dockOpen: boolean;
  /** The terminal's share of the dock when it shares it with the panel (0–1): a share, not px, so
   *  it means the same stacked (a height) and side by side (a width). */
  term: number;
}

const STORAGE_KEY = "exui-layout:v1";
const LEGACY_SIDEBAR_KEY = "exui-sidebar";

// The panel starts open where there is room for it beside or below the chat.
export const DEFAULT_LAYOUT: Record<ScreenShape, ShapeLayout> = {
  wide: { sidebar: "full", dock: 400, dockOpen: true, term: 0.5 },
  tall: { sidebar: "full", dock: 680, dockOpen: true, term: 0.5 },
  short: { sidebar: "rail", dock: 320, dockOpen: false, term: 0.5 },
  phone: { sidebar: "full", dock: 420, dockOpen: false, term: 0.5 },
};

/** Saved layout merged over the defaults; anything malformed falls back to the default. */
export function parseLayout(raw: string | null, legacySidebar: string | null): Record<ScreenShape, ShapeLayout> {
  const out = structuredClone(DEFAULT_LAYOUT);
  if (legacySidebar === "0") {
    out.wide.sidebar = "rail";
    out.tall.sidebar = "rail";
  }
  let saved: unknown;
  try {
    saved = raw ? JSON.parse(raw) : null;
  } catch {
    saved = null;
  }
  if (!saved || typeof saved !== "object") return out;
  for (const shape of Object.keys(out) as ScreenShape[]) {
    const s = (saved as Record<string, Partial<ShapeLayout>>)[shape];
    if (!s || typeof s !== "object") continue;
    if (s.sidebar === "full" || s.sidebar === "rail") out[shape].sidebar = s.sidebar;
    if (typeof s.dock === "number" && Number.isFinite(s.dock) && s.dock > 0) out[shape].dock = Math.round(s.dock);
    if (typeof s.dockOpen === "boolean") out[shape].dockOpen = s.dockOpen;
    if (typeof s.term === "number" && s.term >= 0.1 && s.term <= 0.9) out[shape].term = s.term;
  }
  return out;
}

interface LayoutState {
  shapes: Record<ScreenShape, ShapeLayout>;
  hydrated: boolean;
  /** Reads the saved layout (once, in the browser). */
  hydrate(): void;
  set(shape: ScreenShape, patch: Partial<ShapeLayout>): void;
}

export const useLayout = create<LayoutState>((set, get) => ({
  shapes: DEFAULT_LAYOUT,
  hydrated: false,
  hydrate: () => {
    if (get().hydrated) return;
    set({ shapes: parseLayout(readStorage(STORAGE_KEY), readStorage(LEGACY_SIDEBAR_KEY)), hydrated: true });
  },
  set: (shape, patch) => {
    const shapes = { ...get().shapes, [shape]: { ...get().shapes[shape], ...patch } };
    set({ shapes });
    writeStorage(STORAGE_KEY, JSON.stringify(shapes));
  },
}));

/** The layout for one shape, and a setter bound to it. */
export function useShapeLayout(shape: ScreenShape): [ShapeLayout, (patch: Partial<ShapeLayout>) => void] {
  const layout = useLayout((s) => s.shapes[shape]);
  const setter = useLayout((s) => s.set);
  return [layout, (patch) => setter(shape, patch)];
}
