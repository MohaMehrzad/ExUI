import { describe, expect, it } from "vitest";
import { RESERVED_MAC, SHORTCUTS, comboLabel, matchShortcut, sameKeys, type KeyContext, type KeyLike } from "@/lib/shortcuts";

const key = (over: Partial<KeyLike>): KeyLike => ({ key: "", code: "", metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...over });
const ctx = (over: Partial<KeyContext> = {}): KeyContext => ({ isMac: true, typing: false, inTerminal: false, dialogOpen: false, singleKeys: true, ...over });
const fired = (e: KeyLike, c: KeyContext = ctx()) => matchShortcut(e, c)?.def.id ?? null;

describe("the shortcut list", () => {
  it("never gives two shortcuts the same keys", () => {
    const active = SHORTCUTS.filter((d) => d.when !== "display");
    const clashes: string[] = [];
    active.forEach((a, i) =>
      active.slice(i + 1).forEach((b) => {
        for (const ca of a.combos) for (const cb of b.combos) if (sameKeys(ca, cb)) clashes.push(`${a.id} / ${b.id}`);
      }),
    );
    expect(clashes).toEqual([]);
  });

  it("takes no key macOS or the browser already uses", () => {
    const taken = SHORTCUTS.filter((d) => d.when !== "display").flatMap((d) => d.combos.filter((c) => RESERVED_MAC.some((r) => sameKeys(r, c))).map((c) => `${d.id}: ${comboLabel(c, true)}`));
    expect(taken).toEqual([]);
  });
});

describe("matching", () => {
  it("⌘K on a Mac, Ctrl+K elsewhere, even while typing", () => {
    expect(fired(key({ key: "k", metaKey: true }), ctx({ typing: true }))).toBe("palette");
    expect(fired(key({ key: "k", ctrlKey: true }), ctx({ isMac: false }))).toBe("palette");
    expect(fired(key({ key: "k", ctrlKey: true }))).toBeNull(); // ⌃K is a text-editing key on a Mac
  });

  it("digits match by key position, so ⌃1 works whatever the layout types", () => {
    expect(fired(key({ key: "&", code: "Digit1", ctrlKey: true }))).toBe("session.number");
    expect(matchShortcut(key({ key: "3", code: "Digit3", ctrlKey: true }), ctx())?.combo).toBe(2);
    expect(fired(key({ key: "1", code: "Digit1", ctrlKey: true }), ctx({ isMac: false }))).toBeNull();
  });

  it("single keys stay out of the way of typing, the terminal and dialogs", () => {
    const j = key({ key: "j", code: "KeyJ" });
    expect(fired(j)).toBe("message.next");
    expect(fired(j, ctx({ typing: true }))).toBeNull();
    expect(fired(j, ctx({ inTerminal: true }))).toBeNull();
    expect(fired(j, ctx({ dialogOpen: true }))).toBeNull();
    expect(fired(j, ctx({ singleKeys: false }))).toBeNull();
    expect(fired(key({ key: "J", code: "KeyJ", shiftKey: true }))).toBeNull();
  });

  it("? is typed with Shift, and that is fine", () => {
    expect(fired(key({ key: "?", code: "Slash", shiftKey: true }))).toBe("sheet");
  });

  it("only the terminal and panel keys reach the app from inside the terminal", () => {
    const inTerm = ctx({ inTerminal: true, typing: false });
    expect(fired(key({ key: "`", code: "Backquote", ctrlKey: true }), inTerm)).toBe("terminal");
    expect(fired(key({ key: ".", code: "Period", ctrlKey: true }), inTerm)).toBe("panel");
    expect(fired(key({ key: "b", metaKey: true }), inTerm)).toBeNull();
  });

  it("the palette key works with the palette open; others wait", () => {
    expect(fired(key({ key: "k", metaKey: true }), ctx({ dialogOpen: true }))).toBe("palette");
    expect(fired(key({ key: "b", metaKey: true }), ctx({ dialogOpen: true }))).toBeNull();
  });

  it("writes keys the way each platform does", () => {
    expect(comboLabel({ mod: true, key: "k" }, true)).toBe("⌘K");
    expect(comboLabel({ mod: true, key: "k" }, false)).toBe("Ctrl+K");
    expect(comboLabel({ ctrl: true, code: "Backquote" }, true)).toBe("⌃`");
    expect(comboLabel({ alt: true, key: "Enter" }, true)).toBe("⌥⏎");
  });
});
