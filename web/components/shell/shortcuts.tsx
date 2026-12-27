"use client";

// The one keydown listener for app shortcuts. What the keys are, and when they may fire, lives in
// lib/shortcuts.ts; components say what a shortcut does with useShortcut (the most recently
// mounted handler wins, so a page can take a shortcut over while it is open).

import { Dialog as RDialog } from "radix-ui";
import { Fragment, useEffect, useRef } from "react";
import { create } from "zustand";
import { useCan } from "@/lib/store";
import { Dialog, Kbd } from "@/components/ui";
import { readStorage, useClientValue } from "@/lib/client-values";
import { SHORTCUTS, comboLabel, matchShortcut, type KeyContext, type ShortcutGroup } from "@/lib/shortcuts";

/** localStorage: "off" turns single-letter shortcuts off (Appearance). */
export const SINGLE_KEYS_KEY = "exui-single-keys";

export const isApple = () => /Mac|iPhone|iPad/.test(navigator.userAgent);

type Handler = (combo: number, e: KeyboardEvent) => void;
const handlers = new Map<string, Handler[]>();

/** What a shortcut does while this component is mounted (and `enabled`). */
export function useShortcut(id: string, handler: Handler, enabled = true) {
  const latest = useRef(handler);
  useEffect(() => {
    latest.current = handler;
  });
  useEffect(() => {
    if (!enabled) return;
    const h: Handler = (combo, e) => latest.current(combo, e);
    handlers.set(id, [...(handlers.get(id) ?? []), h]);
    return () => {
      handlers.set(id, (handlers.get(id) ?? []).filter((x) => x !== h));
    };
  }, [id, enabled]);
}

function keyContext(target: EventTarget | null): KeyContext {
  const el = target instanceof Element ? target : null;
  const inTerminal = !!el?.closest(".xterm");
  const typing = !inTerminal && !!el && (el.matches("input, textarea, select") || (el as HTMLElement).isContentEditable);
  const dialogOpen = !!document.querySelector('[role="dialog"][data-state="open"], [role="alertdialog"][data-state="open"], [role="menu"][data-state="open"]');
  return { isMac: isApple(), typing, inTerminal, dialogOpen, singleKeys: readStorage(SINGLE_KEYS_KEY) !== "off" };
}

/** For xterm's key hook: true when this key press belongs to the app, not the program in the terminal. */
export function isAppKeyInTerminal(e: KeyboardEvent): boolean {
  return e.type === "keydown" && matchShortcut(e, { ...keyContext(e.target), inTerminal: true, dialogOpen: false }) !== null;
}

/** Whether ⌃ is held right now (the sidebar shows ⌃1–9 next to sessions meanwhile). */
export const useKeyHints = create<{ ctrl: boolean }>(() => ({ ctrl: false }));

export function ShortcutListener() {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Control") useKeyHints.setState({ ctrl: true });
      if (e.defaultPrevented || e.isComposing) return;
      const hit = matchShortcut(e, keyContext(e.target));
      const list = hit && handlers.get(hit.def.id);
      const handler = list?.[list.length - 1];
      if (!hit || !handler) return;
      e.preventDefault();
      handler(hit.combo, e);
    };
    const release = (e: KeyboardEvent) => e.key === "Control" && useKeyHints.setState({ ctrl: false });
    const reset = () => useKeyHints.setState({ ctrl: false });
    window.addEventListener("keydown", onKey);
    window.addEventListener("keyup", release);
    window.addEventListener("blur", reset);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("keyup", release);
      window.removeEventListener("blur", reset);
    };
  }, []);
  return null;
}

export const useShortcutSheet = create<{ open: boolean; setOpen(open: boolean): void }>((set) => ({ open: false, setOpen: (open) => set({ open }) }));

const GROUPS: ShortcutGroup[] = ["General", "Session", "Conversation", "Message box", "Waiting for you"];

/** Every shortcut, as this platform writes it. Opens with `?` or from the palette. */
export function ShortcutSheet() {
  const open = useShortcutSheet((s) => s.open);
  const setOpen = useShortcutSheet((s) => s.setOpen);
  const apple = useClientValue(isApple, true);
  useShortcut("sheet", () => setOpen(true));
  const canChat = useCan("chat");
  const canApprove = useCan("approve");
  const canTerminal = useCan("terminal");
  const shown = SHORTCUTS.filter((d) => (apple || !d.appleOnly)
    && (canChat || !d.id.startsWith("composer."))
    && (canTerminal || d.id !== "terminal")
    && (canApprove || d.id !== "card.allow"));
  return (
    <Dialog
      open={open}
      onOpenChange={setOpen}
      title="Keyboard shortcuts"
      description="Single-letter keys work when you aren't typing. You can turn them off in Control Center → Appearance."
      className="max-w-2xl"
    >
      <div className="grid gap-x-8 gap-y-5 sm:grid-cols-2">
        {GROUPS.filter((g) => shown.some((d) => d.group === g)).map((g) => (
          <section key={g}>
            <h3 className="mb-1.5 text-xs font-medium text-fg-muted">{g}</h3>
            <dl className="space-y-1">
              {shown
                .filter((d) => d.group === g)
                .map((d) => (
                  <div key={d.id} className="flex items-baseline justify-between gap-4 text-[13px]">
                    <dt className="min-w-0">{d.label}</dt>
                    <dd className="flex shrink-0 gap-1">
                      {d.id === "session.number" ? (
                        <Kbd>{apple ? "⌃1–9" : "Ctrl+1–9"}</Kbd>
                      ) : (
                        d.combos.map((c, i) => (
                          <Fragment key={i}>
                            <Kbd>{comboLabel(c, apple)}</Kbd>
                          </Fragment>
                        ))
                      )}
                    </dd>
                  </div>
                ))}
            </dl>
          </section>
        ))}
      </div>
      <RDialog.Close className="sr-only">Close</RDialog.Close>
    </Dialog>
  );
}
