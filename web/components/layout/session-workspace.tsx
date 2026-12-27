"use client";

// The session page's split: the conversation, and a dock beside it (terminal, session panel).
//   wide  (landscape monitor)   dock to the right, resizable
//   tall  (rotated monitor)     dock below, resizable
//   short (phone on its side)   dock to the right, narrower
//   phone (upright)             dock as a sheet over the chat
// The dock <aside> keeps its place in the tree in every shape (only its classes change), so
// rotating or resizing never remounts the terminal inside it.

import clsx from "clsx";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { Splitter } from "@/components/layout/splitter";
import { DEFAULT_LAYOUT, useShapeLayout } from "@/lib/layout";
import { useScreenShape, type ScreenShape } from "@/lib/screen";

/** Smallest dock and smallest room left for the conversation, per shape (px). */
const LIMITS: Record<Exclude<ScreenShape, "phone">, { dockMin: number; chatMin: number }> = {
  wide: { dockMin: 280, chatMin: 420 },
  tall: { dockMin: 200, chatMin: 320 },
  short: { dockMin: 240, chatMin: 300 },
};

const DOCK_ID = "session-dock";

function useSize(ref: React.RefObject<HTMLElement | null>) {
  const [size, setSize] = useState({ width: 0, height: 0 });
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(([entry]) => {
      if (entry) setSize({ width: entry.contentRect.width, height: entry.contentRect.height });
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, [ref]);
  return size;
}

export function SessionWorkspace({
  chat,
  panel,
  terminal,
  terminalHidden,
  onDismiss,
}: {
  chat: ReactNode;
  /** The session panel, or null when it is closed. */
  panel: ReactNode | null;
  /** The terminal, or null when there is none. A hidden terminal stays mounted (and running). */
  terminal: ReactNode | null;
  terminalHidden: boolean;
  /** Phones: tapping outside the sheet. */
  onDismiss(): void;
}) {
  const shape = useScreenShape();
  const [layout, setLayout] = useShapeLayout(shape);
  const split = useRef<HTMLDivElement>(null);
  const box = useSize(split);
  const hasDock = !!panel || !!terminal;
  const shown = !!panel || (!!terminal && !terminalHidden);
  const beside = shape === "wide" || shape === "short";
  const limits = shape === "phone" ? null : LIMITS[shape];
  const room = shape === "tall" ? box.height : box.width;
  const max = limits ? Math.max(limits.dockMin, room - limits.chatMin) : 0;

  return (
    <div
      ref={split}
      className={clsx("relative flex min-h-0 flex-1", shape === "tall" ? "flex-col" : "flex-row")}
      style={{ "--dock-size": `${layout.dock}px` } as React.CSSProperties}
    >
      {/* Stretch the chat across the size container. In WebKit a percentage height
          here can collapse to the intrinsic rows after a resize or a new reply. */}
      <div className="conversation-pane relative flex min-h-0 min-w-0 flex-1 [container:chat_/_size] [contain:layout_paint]">
        <div className="session-chat flex min-w-0 flex-1 flex-col overflow-x-hidden overflow-y-auto">{chat}</div>
      </div>
      {shown && limits && (
        <Splitter
          orientation={beside ? "vertical" : "horizontal"}
          label={beside ? "Resize session panel width" : "Resize session panel height"}
          size={Math.min(layout.dock, max)}
          min={limits.dockMin}
          max={max}
          panel="after"
          target={split}
          cssVar="--dock-size"
          defaultSize={DEFAULT_LAYOUT[shape].dock}
          controls={DOCK_ID}
          onResize={(dock) => setLayout({ dock })}
        />
      )}
      {shown && shape === "phone" && <div className="fixed inset-0 z-30 bg-(--scrim)" onClick={onDismiss} aria-hidden />}
      {hasDock && (
        <aside
          id={DOCK_ID}
          aria-label="Session panel"
          className={clsx(
            "flex min-h-0 min-w-0 flex-col overflow-hidden [contain:layout_paint]",
            !shown && "hidden",
            shape === "wide" && "floating-dock w-[clamp(280px,var(--dock-size),calc(100%_-_420px))] shrink-0",
            shape === "short" && "floating-dock w-[clamp(240px,var(--dock-size),calc(100%_-_300px))] shrink-0",
            shape === "tall" && "floating-dock h-[clamp(200px,var(--dock-size),calc(100%_-_320px))] w-full shrink-0",
            shape === "phone" && "glass-float glass-sheet fixed inset-x-0 bottom-0 z-40 h-[92dvh] rounded-t-sheet border-t border-edge pb-[env(safe-area-inset-bottom)] animate-in",
          )}
        >
          <DockStack shape={shape} panel={panel} terminal={terminal} terminalHidden={terminalHidden} />
        </aside>
      )}
    </div>
  );
}

/**
 * The panel and the terminal sharing the dock: stacked, or side by side when a rotated monitor
 * gives the dock at least 1024px of width. Each child keeps its slot (absent ones render nothing
 * in it), so opening or closing the panel never remounts the terminal.
 */
function DockStack({ shape, panel, terminal, terminalHidden }: { shape: ScreenShape; panel: ReactNode | null; terminal: ReactNode | null; terminalHidden: boolean }) {
  const [layout, setLayout] = useShapeLayout(shape);
  const box = useRef<HTMLDivElement>(null);
  const size = useSize(box);
  const both = !!panel && !!terminal && !terminalHidden;
  const side = shape === "tall" && size.width >= 1024;
  const [min, otherMin] = side ? [280, 320] : [140, 160];
  const room = side ? size.width : size.height;
  const max = Math.max(min, room - otherMin);
  // Saved as a share of the dock; the splitter works in px.
  const px = Math.round(layout.term * room);
  return (
    <div ref={box} className={clsx("flex min-h-0 min-w-0 flex-1", side ? "flex-row" : "flex-col")} style={{ "--term-size": `${layout.term * 100}%` } as React.CSSProperties}>
      {panel && <div className="flex min-h-0 min-w-0 flex-1 flex-col">{panel}</div>}
      {both && (
        <Splitter
          orientation={side ? "vertical" : "horizontal"}
          label="Resize terminal"
          size={Math.min(Math.max(px, min), max)}
          min={min}
          max={max}
          panel="after"
          target={box}
          cssVar="--term-size"
          defaultSize={Math.round(DEFAULT_LAYOUT[shape].term * room)}
          onResize={(size) => room > 0 && setLayout({ term: Math.min(0.9, Math.max(0.1, size / room)) })}
        />
      )}
      {terminal && (
        <div
          className={clsx(
            "flex min-h-0 min-w-0 flex-col",
            terminalHidden && "hidden",
            !both
              ? "flex-1"
              : side
                ? "w-[clamp(280px,var(--term-size),calc(100%_-_320px))] shrink-0 border-l border-edge"
                : "h-[clamp(140px,var(--term-size),calc(100%_-_160px))] shrink-0 border-t border-edge",
          )}
        >
          {terminal}
        </div>
      )}
    </div>
  );
}
