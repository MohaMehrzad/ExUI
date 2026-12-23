import { describe, expect, it } from "vitest";
import type { Item } from "@/lib/conversation";
import { messageTarget, toolTarget } from "@/lib/transcript-nav";

const user = (key: string): Item => ({ kind: "user", key, uuid: key, text: key, images: [], pending: false, command: null });
const tool = (id: string) => ({ kind: "tool" as const, key: id, id, name: "Read", input: {}, result: null, status: "done" as const });
const assistant = (key: string, ...toolIds: string[]): Item => ({ kind: "assistant", key, model: null, streaming: false, parts: [{ kind: "text", key: `${key}:t`, text: "x", streaming: false }, ...toolIds.map(tool)] });

// 0 user · 1 assistant(t1, t2) · 2 divider · 3 user · 4 assistant(t3)
const items: Item[] = [user("u1"), assistant("a1", "t1", "t2"), { kind: "divider", key: "d", label: "Compacted" }, user("u2"), assistant("a2", "t3")];

describe("message navigation", () => {
  it("skips dividers and notices", () => {
    expect(messageTarget(items, 1, 1)).toEqual({ index: 3 });
    expect(messageTarget(items, 3, -1)).toEqual({ index: 1 });
  });
  it("stops at either end", () => {
    expect(messageTarget(items, 4, 1)).toBeNull();
    expect(messageTarget(items, 0, -1)).toBeNull();
  });
  it("from a visible edge, lands on the first message in view", () => {
    // Nothing focused, rows 1–4 in view: j starts just before 1, k just after 4.
    expect(messageTarget(items, 0, 1)).toEqual({ index: 1 });
    expect(messageTarget(items, 5, -1)).toEqual({ index: 4 });
  });
});

describe("tool call navigation", () => {
  it("walks the calls inside one message, then on to the next message", () => {
    expect(toolTarget(items, { index: 1, toolId: "t1" }, 1)).toEqual({ index: 1, toolId: "t2" });
    expect(toolTarget(items, { index: 1, toolId: "t2" }, 1)).toEqual({ index: 4, toolId: "t3" });
    expect(toolTarget(items, { index: 4, toolId: "t3" }, -1)).toEqual({ index: 1, toolId: "t2" });
  });
  it("from a focused message, goes to its first call, or back to earlier calls", () => {
    expect(toolTarget(items, { index: 1 }, 1)).toEqual({ index: 1, toolId: "t1" });
    expect(toolTarget(items, { index: 3 }, -1)).toEqual({ index: 1, toolId: "t2" });
  });
  it("stops after the last call", () => {
    expect(toolTarget(items, { index: 4, toolId: "t3" }, 1)).toBeNull();
  });
});
