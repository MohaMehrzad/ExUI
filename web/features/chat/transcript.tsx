"use client";

import { AlertTriangle, ArrowDown, RotateCw } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Virtuoso, type VirtuosoHandle } from "react-virtuoso";
import { useShortcut } from "@/components/shell/shortcuts";
import { ErrorBoundary } from "@/components/error-boundary";
import { Kbd, Spinner } from "@/components/ui";
import { buildBaseItems, withDraft, type Item } from "@/lib/conversation";
import { formatDuration, formatTokens } from "@/lib/format";
import { loadOlder, retryLoad } from "@/lib/session-controller";
import { errorMessage } from "@/lib/toast";
import { emptySession } from "@/lib/session-reducer";
import { useSessions } from "@/lib/store";
import { useSessionUi } from "@/lib/session-ui";
import { messageTarget, toolTarget, type NavPosition } from "@/lib/transcript-nav";
import { AssistantMessage, Divider, NoticeLine, UserMessage } from "@/features/chat/messages";

const START_INDEX = 1_000_000;

function Working({ since, tokens }: { since: number | null; tokens: number | null }) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(t);
  }, []);
  const elapsed = since ? formatDuration(Math.max(0, now - since)) : null;
  return (
    <div className="flex items-center gap-3 text-[13px]">
      <span className="flex items-center gap-2">
        <span className="size-1.5 rounded-full bg-working animate-pulse-dot" aria-hidden />
        <span className="text-shimmer font-medium" role="status">
          Working
        </span>
      </span>
      {/* The clock ticks every second: visible, but not read out each time. */}
      {elapsed && (
        <span className="tabular-nums text-fg-faint" aria-hidden>
          {elapsed}
        </span>
      )}
      {tokens ? <span className="tabular-nums text-fg-faint">{formatTokens(tokens)} thinking tokens</span> : null}
      <span className="ml-auto flex items-center gap-1.5 text-[12px] text-fg-faint max-md:hidden">
        <Kbd>Esc</Kbd> to stop
      </span>
    </div>
  );
}

/** What the list's header and footer show (passed as Virtuoso context so they stay mounted). */
interface ListContext {
  loadingOlder: boolean;
  working: boolean;
  since: number | null;
  tokens: number | null;
}

function ListHeader({ context }: { context?: ListContext }) {
  // Room for the spinner only while older messages load (short screens need every row).
  return <div className="transcript-start flex items-center justify-center py-2">{context?.loadingOlder ? <Spinner /> : null}</div>;
}

function ListFooter({ context }: { context?: ListContext }) {
  return (
    <div className="transcript-end mx-auto w-full max-w-(--code-col) px-4 pb-6 pt-2 @2xl/workspace:px-6">
      <div className="mx-auto max-w-(--prose-col)">{context?.working && <Working since={context.since} tokens={context.tokens} />}</div>
    </div>
  );
}

const LIST_COMPONENTS = { Header: ListHeader, Footer: ListFooter };

export function Transcript({ id, cwd }: { id: string; cwd: string | null }) {
  const stored = useSessions((st) => st.sessions[id]);
  const empty = useMemo(() => emptySession(id), [id]);
  const s = stored ?? empty;
  const running = s.runState === "running" || s.runState === "awaiting_input" || s.runState === "starting";
  // Two layers: the stored records change per finished message, the draft per streamed token. Only
  // the last item is rebuilt while Codex writes; every other row keeps its props and skips rendering.
  const base = useMemo(() => buildBaseItems(s.records, s.order, running, s.pending), [s.records, s.order, running, s.pending]);
  const items = useMemo(() => withDraft(base, s.draft), [base, s.draft]);
  const ref = useRef<VirtuosoHandle>(null);
  const [atBottom, setAtBottom] = useState(true);
  const [firstIndex, setFirstIndex] = useState(START_INDEX);
  const prevCount = useRef(0);
  const prevFirstKey = useRef<string | null>(null);
  const [loadingOlder, setLoadingOlder] = useState(false);
  const [olderFailure, setOlderFailure] = useState<{ id: string; cursor: string | null; message: string } | null>(null);
  const olderError = olderFailure?.id === s.id && olderFailure.cursor === s.cursor ? olderFailure.message : null;
  const earlier = async () => {
    if (!s.hasMore || loadingOlder) return;
    setLoadingOlder(true);
    setOlderFailure(null);
    try {
      await loadOlder(s.id);
    } catch (error) {
      setOlderFailure({ id: s.id, cursor: s.cursor, message: errorMessage(error) });
    } finally {
      setLoadingOlder(false);
    }
  };
  const reveal = useSessionUi((st) => st.reveal);
  const revealed = useRef(0);
  const section = useRef<HTMLElement>(null);
  // Follow new rows and streamed text in one place. Enabling Virtuoso's
  // followOutput also schedules scrolls when a row grows past the bottom
  // threshold, even after an upward gesture has released the stream.
  const stuck = useRef(true);
  const scroller = useRef<HTMLElement | null>(null);
  const detach = useRef<() => void>(() => {});
  /** Virtuoso's scroller, with the gestures that mean "I'm scrolling up" (it can mount late). */
  const attachScroller = useCallback((target: HTMLElement | Window | null) => {
    const el = target instanceof HTMLElement ? target : null;
    detach.current();
    detach.current = () => {};
    scroller.current = el;
    if (!el) return;
    let touchY = 0;
    let lastTop = el.scrollTop;
    let lastRange = el.scrollHeight - el.clientHeight;
    let correction: number | null = null;
    let movingUp = false;
    const release = () => {
      if (el.scrollHeight <= el.clientHeight + 1) return;
      movingUp = true;
      lastTop = el.scrollTop;
      stuck.current = false;
    };
    // Navigation to the first row of a long history can coincide with an
    // alert resizing the dock. Respect it even before the scroll event.
    // A short list, by contrast, can clamp to zero while rows are measured.
    const jumpedToStart = (top: number, range: number) => top <= 0 && lastTop > 1 && range >= el.clientHeight;
    // A late bottom notification during an upward gesture must not reattach
    // the stream. Only movement back down to the end resumes following.
    const onScroll = () => {
      const top = el.scrollTop;
      const range = el.scrollHeight - el.clientHeight;
      const remaining = range - top;
      if (!movingUp && top > lastTop && remaining <= 80) stuck.current = true;
      // Rotation, the dock and the typing indicator can clamp scrollTop, then
      // grow the list again before the browser dispatches scroll. Explicit
      // gestures already released the stream, even during a size change.
      if (jumpedToStart(top, range) || (top < lastTop && range === lastRange && correction === null && remaining > 1)) {
        stuck.current = false;
      }
      lastTop = top;
      lastRange = range;
    };
    const followEnd = () => {
      if (!stuck.current) return;
      lastRange = el.scrollHeight - el.clientHeight;
      if (jumpedToStart(el.scrollTop, lastRange)) {
        stuck.current = false;
        return;
      }
      if (el.scrollTop < lastRange - 1) el.scrollTop = el.scrollHeight;
      lastTop = el.scrollTop;
    };
    const onWheel = (e: WheelEvent) => {
      if (e.ctrlKey) return;
      if (e.deltaY < 0) release();
      if (e.deltaY > 0) movingUp = false;
      // A short upward gesture may stay inside Virtuoso's bottom threshold.
      // A return gesture then has no new atBottom event to resume following.
      if (e.deltaY > 0 && el.scrollHeight - el.clientHeight - el.scrollTop <= 80) {
        stuck.current = true;
        followEnd();
      }
    };
    const onTouchStart = (e: TouchEvent) => (touchY = e.touches[0]?.clientY ?? 0);
    const onTouchMove = (e: TouchEvent) => {
      const y = e.touches[0]?.clientY ?? touchY;
      if (y > touchY + 4) release();
      else if (y < touchY - 4) movingUp = false;
      else return;
      touchY = y;
    };
    const onKey = (e: KeyboardEvent) => {
      if (["ArrowUp", "PageUp", "Home"].includes(e.key)) release();
      if (["ArrowDown", "PageDown", "End", " "].includes(e.key)) movingUp = false;
    };
    // A press on the scroll bar itself (the scroller is the target, not a row inside it).
    const onPointer = (e: PointerEvent) => {
      if (e.target === el) {
        stuck.current = false;
        movingUp = false;
      }
    };
    // Virtuoso measures rows on the next frame. Its resulting scrollBy can
    // arrive *after* we've pinned a streamed reply, without another resize.
    // Recheck just after its measurement, still honoring any intervening
    // wheel, touch, keyboard or scrollbar gesture through stuck.current.
    const grow = new ResizeObserver(() => {
      if (!stuck.current) return;
      followEnd();
      if (correction !== null) cancelAnimationFrame(correction);
      correction = requestAnimationFrame(() => {
        correction = requestAnimationFrame(() => {
          correction = null;
          followEnd();
        });
      });
    });
    // Momentum can finish at an older bottom after another chunk arrives.
    el.addEventListener("scroll", onScroll, { passive: true });
    el.addEventListener("scrollend", followEnd);
    // Virtuoso's first child is a fixed-height viewport. Streaming text
    // resizes the list inside it, while the working indicator resizes the footer.
    grow.observe(el);
    const viewport = el.querySelector('[data-viewport-type="element"]');
    if (viewport) {
      // Include the list's virtual padding as rows enter or leave the window.
      for (const child of viewport.children) grow.observe(child, { box: "border-box" });
    }
    // Process direction before the browser scrolls. Otherwise a concurrent
    // resize can pin the viewport again before the wheel event arrives.
    el.addEventListener("wheel", onWheel, { passive: false });
    el.addEventListener("touchstart", onTouchStart, { passive: true });
    el.addEventListener("touchmove", onTouchMove, { passive: true });
    el.addEventListener("keydown", onKey);
    el.addEventListener("pointerdown", onPointer);
    detach.current = () => {
      if (correction !== null) cancelAnimationFrame(correction);
      grow.disconnect();
      el.removeEventListener("scroll", onScroll);
      el.removeEventListener("scrollend", followEnd);
      el.removeEventListener("wheel", onWheel);
      el.removeEventListener("touchstart", onTouchStart);
      el.removeEventListener("touchmove", onTouchMove);
      el.removeEventListener("keydown", onKey);
      el.removeEventListener("pointerdown", onPointer);
    };
  }, []);
  useEffect(() => () => detach.current(), []);
  // The scroll-then-focus in flight. Only the next one (or unmounting) cancels it: items change
  // with every streamed token, so tying it to an effect would drop it mid-stream.
  const pending = useRef(0);
  useEffect(() => () => cancelAnimationFrame(pending.current), []);

  /** Scrolls item `index` into view, then focuses `selector` once Virtuoso has rendered the row. */
  const bringIntoView = useCallback((index: number, selector: string, flash = false) => {
    cancelAnimationFrame(pending.current);
    stuck.current = false;
    ref.current?.scrollToIndex({ index, align: "center" });
    let tries = 0;
    const focus = () => {
      const el = section.current?.querySelector<HTMLElement>(selector);
      if (!el) {
        if (tries++ < 30) pending.current = requestAnimationFrame(focus);
        return;
      }
      el.focus({ preventScroll: true });
      if (flash) {
        const row = el.closest<HTMLElement>("[data-tool-id]") ?? el;
        row.dataset.revealed = "";
        setTimeout(() => delete row.dataset.revealed, 1600);
      }
    };
    pending.current = requestAnimationFrame(focus);
  }, []);

  // "Show in conversation" from the session panel.
  useEffect(() => {
    if (!reveal || reveal.nonce === revealed.current) return;
    revealed.current = reveal.nonce;
    const index = items.findIndex((i) => i.kind === "assistant" && i.parts.some((p) => p.kind === "tool" && p.id === reveal.toolId));
    if (index >= 0) bringIntoView(index, `[data-tool-id="${CSS.escape(reveal.toolId)}"] > button`, true);
  }, [reveal, items, bringIntoView]);

  /** Where j / k / ] / [ start: the focused row (and tool call), else the edge of what is in view. */
  const position = (dir: 1 | -1): NavPosition => {
    const active = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const row = active?.closest<HTMLElement>("[data-item-key]");
    if (row && section.current?.contains(row)) {
      const index = items.findIndex((i) => i.key === row.dataset.itemKey);
      if (index >= 0) return { index, toolId: active?.closest<HTMLElement>("[data-tool-id]")?.dataset.toolId };
    }
    const box = section.current?.getBoundingClientRect();
    const visible = [...(section.current?.querySelectorAll<HTMLElement>("[data-item-key]") ?? [])]
      .filter((r) => {
        const b = r.getBoundingClientRect();
        return !!box && b.bottom > box.top && b.top < box.bottom;
      })
      .map((r) => items.findIndex((i) => i.key === r.dataset.itemKey))
      .filter((i) => i >= 0);
    if (!visible.length) return { index: dir === 1 ? -1 : items.length };
    return { index: dir === 1 ? Math.min(...visible) - 1 : Math.max(...visible) + 1 };
  };
  const go = (t: NavPosition | null) => {
    if (!t) return;
    bringIntoView(t.index, t.toolId ? `[data-tool-id="${CSS.escape(t.toolId)}"] > button` : `[data-item-key="${CSS.escape(items[t.index]!.key)}"]`);
  };
  useShortcut("message.next", () => go(messageTarget(items, position(1).index, 1)));
  useShortcut("message.previous", () => go(messageTarget(items, position(-1).index, -1)));
  useShortcut("tool.next", () => go(toolTarget(items, position(1), 1)));
  useShortcut("tool.previous", () => go(toolTarget(items, position(-1), -1)));

  // Keep the scroll position stable when older items are prepended.
  useEffect(() => {
    const firstKey = items[0]?.key ?? null;
    if (prevFirstKey.current && firstKey !== prevFirstKey.current) {
      const oldFirstIdx = items.findIndex((i) => i.key === prevFirstKey.current);
      if (oldFirstIdx > 0) setFirstIndex((f) => f - oldFirstIdx);
    }
    prevFirstKey.current = firstKey;
    prevCount.current = items.length;
  }, [items]);

  if (!s.loaded) {
    return (
      <div className="flex flex-1 items-center justify-center">
        <Spinner />
      </div>
    );
  }

  const context: ListContext = {
    loadingOlder: s.hasMore && loadingOlder,
    working: running && s.runState !== "awaiting_input",
    since: s.turnStartedAt,
    tokens: s.thinkingTokens,
  };

  return (
    <section ref={section} aria-label="Conversation" className="transcript relative flex min-h-0 flex-1 flex-col">
      {s.historyWarning && (
        <div role="alert" className="flex shrink-0 items-center gap-2 border-b border-edge px-3 py-2 text-[13px]">
          <AlertTriangle className="size-4 shrink-0 text-warn" aria-hidden />
          <span className="min-w-0 break-words">{s.historyWarning}</span>
        </div>
      )}
      {olderError && s.hasMore && (
        <div role="alert" className="flex shrink-0 items-center justify-center gap-2 border-b border-edge px-3 py-2 text-[13px]">
          <span className="min-w-0 break-words">Earlier messages couldn’t load. {olderError}</span>
          <button type="button" className="shrink-0 rounded-control px-2 py-1 font-medium text-accent hover:bg-hover" onClick={() => void earlier()}>
            Retry earlier messages
          </button>
        </div>
      )}
      {(items.length > 0 || running) && s.error && (
        <div role="alert" className="flex shrink-0 items-center justify-center gap-2 border-b border-edge px-3 py-2 text-[13px]">
          <AlertTriangle className="size-4 shrink-0 text-warn" aria-hidden />
          <span className="min-w-0 break-words">History may be out of date. {s.error}</span>
          <button type="button" className="shrink-0 rounded-control px-2 py-1 font-medium text-accent hover:bg-hover" onClick={() => void retryLoad(s.id)}>
            Try again
          </button>
        </div>
      )}
      {items.length === 0 && !running && s.error ? (
        <div role="alert" className="flex h-full flex-col items-center justify-center gap-2 px-6 text-center text-[13px]">
          <AlertTriangle className="size-5 text-warn" aria-hidden />
          <p className="font-medium">This conversation couldn&apos;t be loaded.</p>
          <p className="max-w-sm break-words text-fg-muted">{s.error}</p>
          <button type="button" onClick={() => void retryLoad(s.id)} className="mt-1 inline-flex items-center gap-1.5 rounded-control px-2 py-1 font-medium text-accent hover:bg-hover">
            <RotateCw className="size-3.5" aria-hidden /> Try again
          </button>
        </div>
      ) : items.length === 0 && !running ? (
        <div className="flex h-full items-center justify-center text-[13px] text-fg-faint">No messages yet.</div>
      ) : (
        <Virtuoso<Item, ListContext>
          ref={ref}
          scrollerRef={attachScroller}
          className="transcript-flow min-h-0 flex-1"
          data={items}
          context={context}
          firstItemIndex={firstIndex}
          initialTopMostItemIndex={{ index: "LAST", align: "end" }}
          computeItemKey={(_, item: Item) => item.key}
          atBottomStateChange={setAtBottom}
          atBottomThreshold={80}
          increaseViewportBy={{ top: 600, bottom: 400 }}
          startReached={() => { if (!olderError) void earlier(); }}
          components={LIST_COMPONENTS}
          itemContent={(_, item: Item) => (
            // Each row is as wide as the code column and an inline-size container (code breaks
            // out of the prose column against it); prose inside is centred at prose width.
            <div data-item-key={item.key} tabIndex={-1} className="@container mx-auto w-full max-w-(--code-col) px-4 py-[calc(var(--stack-gap)/2)] @2xl/workspace:px-6">
              {/* One message in an unexpected shape must not take the whole conversation down. */}
              <ErrorBoundary what="This message" compact resetKey={item}>
                {item.kind === "user" ? (
                  <UserMessage item={item} />
                ) : item.kind === "assistant" ? (
                  <AssistantMessage item={item} cwd={cwd} steps={s.subagentSteps} />
                ) : item.kind === "divider" ? (
                  <Divider label={item.label} />
                ) : (
                  <NoticeLine item={item} />
                )}
              </ErrorBoundary>
            </div>
          )}
        />
      )}
      {!atBottom && items.length > 0 && (
        <button
          type="button"
          onClick={() => {
            stuck.current = true;
            const instant = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
            ref.current?.scrollToIndex({ index: "LAST", align: "end", behavior: instant ? "auto" : "smooth" });
          }}
          className="glass-float absolute bottom-3 left-1/2 flex size-8 -translate-x-1/2 items-center justify-center rounded-full border border-edge text-fg-muted hover:text-fg pointer-coarse:size-10"
          aria-label="Scroll to latest"
        >
          <ArrowDown className="size-4" />
        </button>
      )}
    </section>
  );
}
