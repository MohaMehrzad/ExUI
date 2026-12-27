"use client";

import { createContext, useContext, useEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode, type RefObject } from "react";
import { useDisplayPref } from "@/lib/use-display-pref";
import type { GlassSurface } from "@/vendor/liquid-glass/dist/glass-surface";

type Runtime = typeof import("./glass-runtime");
type Material = { kit: Runtime; surface: GlassSurface; motion: boolean; theme: string };
const Glass = createContext<Material | null>(null);
const contrast = "(forced-colors: active), (prefers-contrast: more)";
const opaque = "(prefers-reduced-transparency: reduce)";
const still = "(prefers-reduced-motion: reduce)";

function subscribe(update: () => void) {
  if (typeof matchMedia !== "function") return () => {};
  const queries = [contrast, opaque, still].map((q) => matchMedia(q));
  for (const q of queries) q.addEventListener("change", update);
  return () => {
    for (const q of queries) q.removeEventListener("change", update);
  };
}

function appearance(auto: boolean) {
  if (typeof matchMedia !== "function" || typeof WebGL2RenderingContext === "undefined" ||
      matchMedia(contrast).matches || (auto && matchMedia(opaque).matches)) return "off";
  return matchMedia(still).matches ? "still" : "interactive";
}

function observeTheme(update: () => void) {
  const observer = new MutationObserver(update);
  observer.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
  return () => observer.disconnect();
}

export function GlassProvider({ children }: { children: ReactNode }) {
  const choice = useDisplayPref("glass");
  const theme = useSyncExternalStore(observeTheme, () => document.documentElement.dataset.theme ?? "light", () => "light");
  const mode = useSyncExternalStore(subscribe, () => choice === "solid" ? "off" : appearance(choice === "auto"), () => "off");
  const [kit, setKit] = useState<Runtime | null>(null);
  const enabled = mode !== "off";
  useEffect(() => {
    if (!enabled || kit) return;
    let active = true;
    // A stale or offline page can lose a lazy chunk. The native controls remain usable.
    void import("./glass-runtime").then((runtime) => {
      if (active) setKit(runtime);
    }).catch(() => {});
    return () => { active = false; };
  }, [enabled, kit]);

  const material = useMemo<Material | null>(() => !kit || mode === "off" ? null : {
    kit, theme,
    surface: choice === "glass" ? "liquid" : choice === "frosted" ? "frosted" : "hybrid",
    motion: mode === "interactive",
  }, [choice, kit, mode, theme]);
  // Switching materials must never remount an editor, a draft, or the focused control.
  return <Glass.Provider value={material}>{children}</Glass.Provider>;
}

// Only an explicitly marked decorative scene may be rasterized. Everything else,
// including a missing scene's document.body fallback, is excluded from both passes.
const scene = { backdrop: "[data-glass-scene]", except: ":not([data-glass-scene],[data-glass-art])" };
const quiet = { pointerLight: false };
// The kit's default dark liquid mixes in 60% black. The field is already
// calibrated for our labels, so keep the optics and transmit its colours.
const clearTint = .045;

/** First child of a data-glass-host button. Tinted buttons use their own CSS fill. */
export function ButtonGlass({ tinted = false, pull = true }: { tinted?: boolean; pull?: boolean }) {
  const glass = useContext(Glass);
  if (!glass) return null;
  const { kit, surface, motion } = glass;
  return (
    <kit.GlassLayer {...scene} surface={surface} material={tinted ? "tinted" : "clear"} tint={tinted ? undefined : clearTint}
      swell={motion} pull={motion && pull} optics={motion ? undefined : quiet} />
  );
}

/** A stationary surface behind content, separate from focus, overflow and drag targets. */
export function GlassPanel() {
  const glass = useContext(Glass);
  const Layer = glass?.kit.GlassLayer;
  return (
    <span aria-hidden="true" className="glass-plane" data-glass-host="">
      {glass && Layer && <Layer {...scene} surface={glass.surface} tint={clearTint} swell={false} optics={glass.motion ? undefined : quiet} />}
    </span>
  );
}

// GlassCard's liquid preset and GlassDialog's pane, applied to a GlassLayer
// so the same explicit backdrop allowlist also protects portalled dialogs.
const pane = {
  frame: true, bendMode: "radial", bendDepth: .7, bendCurve: 12,
  borderColor: "#000000", borderAlpha: 0, borderWidth: .95,
  outlineColor: "#000000", outlineAlpha: 0, outlineWidth: .1,
  frostMix: .89, frostEdge: 1.15, saturation: 1.5, refraction: 1,
  dispersion: 0, magnify: 0, light: 0, cursorLight: false, pointerLight: false, shadow: 0,
} as const;

/** The kit's GlassDialog pane. Long scrolling lists keep their original opaque
 * surface so the frame never travels through the middle of the content. */
export function PopupGlass() {
  const glass = useContext(Glass);
  const plane = useRef<HTMLSpanElement>(null);
  const [fits, setFits] = useState(false);
  const enabled = !!glass;
  useEffect(() => {
    const popup = plane.current?.parentElement;
    if (!popup || !enabled || typeof ResizeObserver === "undefined") return;
    const check = () => setFits(popup.scrollTop === 0 && popup.scrollHeight <= popup.clientHeight + 1);
    const observer = new ResizeObserver(check);
    observer.observe(popup);
    popup.addEventListener("scroll", check);
    return () => {
      observer.disconnect();
      popup.removeEventListener("scroll", check);
    };
  }, [enabled]);
  if (!glass) return null;
  const { kit } = glass;
  return (
    <span ref={plane} aria-hidden="true" className="glass-plane popup-plane" data-glass-host="">
      {fits && <kit.GlassLayer {...scene} surface="liquid" swell={false} tint={clearTint} blur={10.25}
        optics={{
          ...pane,
          dark: { borderColor: "#ffffff", borderAlpha: 0, outlineAlpha: .17 },
        }} />}
    </span>
  );
}

// The optical preset and split-off clear button from the kit's GlassInput.
const field = {
  outlineColor: "#000000", outlineAlpha: .13, outlineWidth: .85,
  inner: .25, reflection: .25, caustic: .25, rim: .75, mirror: .25, saturation: 2,
  shadow: 1.74, shadowSoftness: 4.17, shadowOffset: 1.82, shadowFlush: true,
};

export function SearchGlass({ filled }: { filled: boolean }) {
  const glass = useContext(Glass);
  if (!glass) return null;
  const { kit, surface, motion } = glass;
  return (
    <kit.GlassLayer {...scene} surface={surface} tint={clearTint} swell={false}
      droplet={motion ? (filled ? "apart" : "merged") : "none"} optics={motion ? field : quiet} />
  );
}

export function SwitchLens({ checked, preview }: { checked: boolean; preview: number | null }) {
  const glass = useContext(Glass);
  if (!glass?.motion) return null;
  const { SwitchGlass } = glass.kit;
  return <SwitchGlass checked={checked} preview={preview} />;
}

/** The kit's traveling lens paints its option labels. Use it only for fixed, public choices. */
export function OptionGlass({ group, value }: { group: RefObject<HTMLDivElement | null>; value: string | null }) {
  const glass = useContext(Glass);
  const [singleRow, setSingleRow] = useState(false);
  const move = glass?.motion;
  useEffect(() => {
    const root = group.current;
    if (!root || !move || typeof ResizeObserver === "undefined") return;
    // The kit drags along one axis. Wrapped controls keep their normal radio behavior.
    const items = Array.from(root.querySelectorAll<HTMLElement>('[role="radio"]'));
    const observer = new ResizeObserver(() => {
      setSingleRow(items.length > 1 && items.every((item) => item.offsetWidth > 0 && item.offsetTop === items[0]?.offsetTop));
    });
    observer.observe(root);
    for (const item of items) observer.observe(item);
    return () => observer.disconnect();
  }, [group, move]);

  if (!glass) return null;
  const { kit, surface } = glass;
  return (
    <>
      {surface !== "liquid" && <kit.GlassLayer {...scene} surface={surface} swell={false} optics={quiet} />}
      {/* The lens caches label colors. Only it needs a fresh measurement on theme change. */}
      {move && singleRow && <kit.GlassLens key={glass.theme} value={value} surface={surface} orientation="horizontal" />}
    </>
  );
}
