"use client";

// A draggable divider between two regions, following the WAI-ARIA window-splitter pattern: a
// focusable role="separator" with a value; arrow keys resize, Home/End jump to the limits, Enter
// collapses and restores, double-click resets. Dragging writes a CSS variable straight onto the
// target element (no React render per frame) and reports the final size once, on release.

import clsx from "clsx";
import { useRef, type RefObject } from "react";

/** px per arrow-key press (Shift: four times as far). */
export const KEY_STEP = 16;

export type SplitterOrientation = "vertical" | "horizontal";
/** Where the resized panel sits: after the splitter (right or below) or before it (left or above). */
export type PanelSide = "after" | "before";

export const clamp = (n: number, min: number, max: number) => Math.min(Math.max(n, min), Math.max(min, max));

/** The panel's new size when the splitter itself moves by `moveBy` px along its axis. */
export function sizeAfterMove(size: number, moveBy: number, panel: PanelSide, min: number, max: number): number {
  return clamp(panel === "after" ? size - moveBy : size + moveBy, min, max);
}

/** How far a key moves the splitter, in px (negative: left/up), or null for keys it ignores. */
export function keyMove(key: string, shift: boolean, orientation: SplitterOrientation): number | null {
  const step = shift ? KEY_STEP * 4 : KEY_STEP;
  const back = orientation === "vertical" ? "ArrowLeft" : "ArrowUp";
  const forward = orientation === "vertical" ? "ArrowRight" : "ArrowDown";
  if (key === back) return -step;
  if (key === forward) return step;
  return null;
}

export interface SplitterProps {
  /** vertical: a vertical bar between left and right. horizontal: a bar between top and bottom. */
  orientation: SplitterOrientation;
  label: string;
  /** The panel's current size, px. */
  size: number;
  min: number;
  max: number;
  panel: PanelSide;
  /** Element that carries `cssVar` (the size the panel reads while dragging). */
  target: RefObject<HTMLElement | null>;
  cssVar: `--${string}`;
  onResize(size: number): void;
  /** Size restored by double-click. */
  defaultSize?: number;
  /** id of the panel it resizes. */
  controls?: string;
  className?: string;
}

export function Splitter({ orientation, label, size, min, max, panel, target, cssVar, onResize, defaultSize, controls, className }: SplitterProps) {
  const self = useRef<HTMLDivElement>(null);
  const drag = useRef<{ from: number; startSize: number; size: number; frame: number } | null>(null);
  const beforeCollapse = useRef<number | null>(null);
  const vertical = orientation === "vertical";

  const paint = (px: number) => {
    target.current?.style.setProperty(cssVar, `${px}px`);
    self.current?.setAttribute("aria-valuenow", String(Math.round(px)));
  };

  const commit = (next: number) => {
    const px = Math.round(clamp(next, min, max));
    paint(px);
    if (px !== size) onResize(px);
  };

  const finish = () => {
    const d = drag.current;
    if (!d) return;
    cancelAnimationFrame(d.frame);
    drag.current = null;
    delete document.documentElement.dataset.resizing;
    commit(d.size);
  };

  return (
    <div
      ref={self}
      role="separator"
      tabIndex={0}
      aria-label={label}
      aria-orientation={orientation}
      aria-valuenow={Math.round(size)}
      aria-valuemin={Math.round(min)}
      aria-valuemax={Math.round(max)}
      aria-controls={controls}
      title={`${label} (drag, or use the arrow keys)`}
      className={clsx(
        "group relative z-10 flex shrink-0 touch-none select-none items-center justify-center outline-none",
        // A wide invisible hit area around a hairline; negative margins keep the layout unchanged.
        vertical
          ? "-mx-1 w-2 cursor-col-resize pointer-coarse:-mx-3 pointer-coarse:w-6"
          : "-my-1 h-2 cursor-row-resize pointer-coarse:-my-3 pointer-coarse:h-6",
        className,
      )}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        e.preventDefault();
        e.currentTarget.setPointerCapture(e.pointerId);
        drag.current = { from: vertical ? e.clientX : e.clientY, startSize: size, size, frame: 0 };
        document.documentElement.dataset.resizing = orientation;
      }}
      onPointerMove={(e) => {
        const d = drag.current;
        if (!d) return;
        d.size = sizeAfterMove(d.startSize, (vertical ? e.clientX : e.clientY) - d.from, panel, min, max);
        if (!d.frame) {
          d.frame = requestAnimationFrame(() => {
            d.frame = 0;
            paint(d.size);
          });
        }
      }}
      onPointerUp={finish}
      onPointerCancel={finish}
      onLostPointerCapture={finish}
      onDoubleClick={() => defaultSize !== undefined && commit(defaultSize)}
      onKeyDown={(e) => {
        const move = keyMove(e.key, e.shiftKey, orientation);
        if (move !== null) {
          e.preventDefault();
          commit(sizeAfterMove(size, move, panel, min, max));
        } else if (e.key === "Home" || e.key === "End") {
          e.preventDefault();
          commit(e.key === "Home" ? min : max);
        } else if (e.key === "Enter") {
          e.preventDefault();
          if (size > min) {
            beforeCollapse.current = size;
            commit(min);
          } else {
            commit(beforeCollapse.current ?? defaultSize ?? max);
          }
        }
      }}
    >
      <span
        aria-hidden
        className={clsx(
          "rounded-full bg-edge transition-colors group-hover:bg-accent/60 group-focus-visible:bg-accent group-active:bg-accent",
          vertical ? "h-full w-px group-hover:w-0.5 group-focus-visible:w-0.5" : "h-px w-full group-hover:h-0.5 group-focus-visible:h-0.5",
        )}
      />
    </div>
  );
}
