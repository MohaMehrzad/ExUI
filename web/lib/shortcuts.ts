// Every keyboard shortcut in one place: what it does, its keys, and when it may fire. The runtime
// (components/shell/shortcuts.tsx) matches key presses against this list; the shortcut sheet shows
// it; lib/shortcuts.test.ts checks that no two shortcuts share keys and that none takes a key
// macOS or the browser already uses.

export interface Combo {
  /** event.key, for characters whose position varies by layout ("?", "j"). */
  key?: string;
  /** event.code, for keys whose character changes with modifiers ("Digit1", "Backquote"). */
  code?: string;
  /** ⌘ on Apple devices, Ctrl elsewhere. */
  mod?: boolean;
  /** The Control key itself (⌃ on a Mac). */
  ctrl?: boolean;
  alt?: boolean;
  shift?: boolean;
}

export type ShortcutGroup = "General" | "Session" | "Conversation" | "Message box" | "Waiting for you";

export interface ShortcutDef {
  id: string;
  label: string;
  group: ShortcutGroup;
  combos: Combo[];
  /**
   * anywhere: also while typing. keys: only when no field, terminal or dialog has focus (single
   * keys; they can be turned off). display: handled by its own component, listed for the sheet.
   */
  when: "anywhere" | "keys" | "display";
  /** Also reaches the app while the terminal has focus. */
  inTerminal?: boolean;
  /** Also while a dialog (like the palette) is open. */
  inDialog?: boolean;
  /** Only on Apple devices (elsewhere the same keys switch browser tabs). */
  appleOnly?: boolean;
}

const digits = Array.from({ length: 9 }, (_, i) => ({ ctrl: true, code: `Digit${i + 1}` }));

export const SHORTCUTS: ShortcutDef[] = [
  { id: "palette", label: "Search sessions, folders and actions", group: "General", combos: [{ mod: true, key: "k" }], when: "anywhere", inDialog: true },
  { id: "sidebar", label: "Show or narrow the sidebar", group: "General", combos: [{ mod: true, key: "b" }], when: "anywhere" },
  { id: "sheet", label: "Show these shortcuts", group: "General", combos: [{ key: "?" }], when: "keys" },
  { id: "session.number", label: "Go to session 1–9 in the sidebar", group: "General", combos: digits, when: "anywhere", appleOnly: true },
  { id: "waiting.next", label: "Go to the next session waiting for you", group: "General", combos: [{ key: "w" }], when: "keys" },
  { id: "terminal", label: "Open the terminal, or switch between it and the chat", group: "Session", combos: [{ ctrl: true, code: "Backquote" }], when: "anywhere", inTerminal: true },
  { id: "panel", label: "Show the session panel, or hide it", group: "Session", combos: [{ ctrl: true, code: "Period" }], when: "anywhere", inTerminal: true },
  { id: "composer.focus", label: "Write a message", group: "Conversation", combos: [{ key: "c" }], when: "keys" },
  { id: "message.next", label: "Next message", group: "Conversation", combos: [{ key: "j" }], when: "keys" },
  { id: "message.previous", label: "Previous message", group: "Conversation", combos: [{ key: "k" }], when: "keys" },
  { id: "tool.next", label: "Next tool call", group: "Conversation", combos: [{ key: "]" }], when: "keys" },
  { id: "tool.previous", label: "Previous tool call", group: "Conversation", combos: [{ key: "[" }], when: "keys" },
  { id: "composer.send", label: "Send (while Codex works: queue it)", group: "Message box", combos: [{ key: "Enter" }], when: "display" },
  { id: "composer.now", label: "Steer the current turn", group: "Message box", combos: [{ alt: true, key: "Enter" }], when: "display" },
  { id: "composer.newline", label: "New line", group: "Message box", combos: [{ shift: true, key: "Enter" }], when: "display" },
  { id: "composer.mode", label: "Switch permission mode", group: "Message box", combos: [{ shift: true, key: "Tab" }], when: "display" },
  { id: "composer.stop", label: "Stop Codex", group: "Message box", combos: [{ key: "Escape" }], when: "display" },
  { id: "composer.slash", label: "Commands", group: "Message box", combos: [{ key: "/" }], when: "display" },
  { id: "composer.mention", label: "Mention a file", group: "Message box", combos: [{ key: "@" }], when: "display" },
  { id: "card.allow", label: "Allow", group: "Waiting for you", combos: [{ key: "Enter" }], when: "display" },
  { id: "card.deny", label: "Deny", group: "Waiting for you", combos: [{ key: "Escape" }], when: "display" },
];

/** Keys macOS, Safari or Chrome already use (the shortcuts above must not take them). */
export const RESERVED_MAC: Combo[] = [
  ...Array.from({ length: 9 }, (_, i) => ({ mod: true, code: `Digit${i + 1}` })), // switch tab
  ...Array.from({ length: 10 }, (_, i) => ({ alt: true, code: `Digit${i}` })), // types ¡™£¢…
  ...["t", "w", "n", "q", "r", "l", "d", "e", "f", "g", "h", "j", "m", "p", "s", "y", ",", "."].map((key) => ({ mod: true, key })),
  { mod: true, key: "[" },
  { mod: true, key: "]" },
  { mod: true, shift: true, key: "[" },
  { mod: true, shift: true, key: "]" },
  { mod: true, key: "/" },
  { mod: true, shift: true, key: "/" },
  { mod: true, code: "Backquote" }, // next window
  { ctrl: true, key: "Tab" },
  { ctrl: true, shift: true, key: "Tab" },
  ...["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"].map((key) => ({ ctrl: true, key })), // Mission Control
  ...["a", "e", "k", "n", "p", "f", "b", "d", "h", "t", "o", "l", "y"].map((key) => ({ ctrl: true, key })), // text editing
  { mod: true, key: " " },
  { ctrl: true, key: " " },
];

export interface KeyLike {
  key: string;
  code: string;
  metaKey: boolean;
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
}

/** Shift matters for letters and named keys; for symbols like "?" it is part of typing them. */
const shiftIsPartOfKey = (key: string) => key.length === 1 && !/[a-z0-9]/i.test(key);

export function comboMatches(c: Combo, e: KeyLike, isMac: boolean): boolean {
  if (c.code ? e.code !== c.code : c.key === undefined || e.key.toLowerCase() !== c.key.toLowerCase()) return false;
  if (c.key && /^[a-z]$/.test(c.key) && e.key !== c.key && !c.shift) return false; // "J" is not "j"
  const wantMeta = isMac ? !!c.mod : false;
  const wantCtrl = isMac ? !!c.ctrl : !!c.mod || !!c.ctrl;
  if (e.metaKey !== wantMeta || e.ctrlKey !== wantCtrl || e.altKey !== !!c.alt) return false;
  if (!(c.key && shiftIsPartOfKey(c.key)) && e.shiftKey !== !!c.shift) return false;
  return true;
}

export interface KeyContext {
  isMac: boolean;
  /** Focus is in a text field (the terminal's own input doesn't count). */
  typing: boolean;
  inTerminal: boolean;
  dialogOpen: boolean;
  singleKeys: boolean;
}

/** The shortcut this key press triggers here, if any. */
export function matchShortcut(e: KeyLike, ctx: KeyContext, defs: ShortcutDef[] = SHORTCUTS): { def: ShortcutDef; combo: number } | null {
  for (const def of defs) {
    if (def.when === "display" || (def.appleOnly && !ctx.isMac)) continue;
    const combo = def.combos.findIndex((c) => comboMatches(c, e, ctx.isMac));
    if (combo < 0) continue;
    if (ctx.inTerminal && !def.inTerminal) continue;
    if (ctx.dialogOpen && !def.inDialog) continue;
    if (def.when === "keys" && (ctx.typing || ctx.inTerminal || !ctx.singleKeys)) continue;
    return { def, combo };
  }
  return null;
}

/** "⌘K", "⌃`", "Ctrl+K": how a combo is written on this platform. */
export function comboLabel(c: Combo, isMac: boolean): string {
  const names: Record<string, string> = { Backquote: "`", Period: ".", Enter: "⏎", Escape: "Esc", Tab: "Tab", ArrowUp: "↑", ArrowDown: "↓" };
  const key = c.code?.startsWith("Digit") ? c.code.slice(5) : (names[c.code ?? c.key ?? ""] ?? (c.key ?? "").toUpperCase());
  if (isMac) return `${c.ctrl ? "⌃" : ""}${c.alt ? "⌥" : ""}${c.shift ? "⇧" : ""}${c.mod ? "⌘" : ""}${key}`;
  return [c.mod || c.ctrl ? "Ctrl" : "", c.alt ? "Alt" : "", c.shift ? "Shift" : "", key].filter(Boolean).join("+");
}

/** Two combos that the same key press would both match. */
export function sameKeys(a: Combo, b: Combo): boolean {
  const k = (c: Combo) => `${c.code ?? ""}|${(c.key ?? "").toLowerCase()}|${!!c.mod}|${!!c.ctrl}|${!!c.alt}|${!!c.shift}`;
  return k(a) === k(b);
}
