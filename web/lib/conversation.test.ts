import { describe, expect, it } from "vitest";
import { buildBaseItems, buildItems, withDraft, type Item, type Part } from "@/lib/conversation";
import type { ChatRecord } from "@/lib/types";

const user = (uuid: string, text: string): ChatRecord => ({ type: "user", uuid, message: { role: "user", content: text } }) as unknown as ChatRecord;
const todo = (uuid: string, id: string, done: number): ChatRecord =>
  ({
    type: "assistant",
    uuid,
    message: {
      id: `msg_${uuid}`,
      model: "m",
      content: [{ type: "tool_use", id, name: "TodoWrite", input: { todos: [{ content: "a", status: done > 0 ? "completed" : "pending" }, { content: "b", status: "pending" }] } }],
    },
  }) as unknown as ChatRecord;
const text = (uuid: string, t: string): ChatRecord =>
  ({ type: "assistant", uuid, message: { id: `msg_${uuid}`, model: "m", content: [{ type: "text", text: t }] } }) as unknown as ChatRecord;

function recordsOf(list: ChatRecord[]) {
  return { records: Object.fromEntries(list.map((r) => [r.uuid, r])) as Record<string, ChatRecord>, order: list.map((r) => r.uuid!) };
}

const tools = (items: Item[]) => items.flatMap((i) => (i.kind === "assistant" ? i.parts.filter((p): p is Extract<Part, { kind: "tool" }> => p.kind === "tool") : []));

describe("todo lists", () => {
  it("keeps only the latest TodoWrite open; earlier ones are marked superseded", () => {
    const { records, order } = recordsOf([user("u1", "go"), todo("a1", "t1", 0), todo("a2", "t2", 1)]);
    const [first, second] = tools(buildItems(records, order, null, false));
    expect(first!.superseded).toBe(true);
    expect(second!.superseded).toBeUndefined();
  });
});

describe("streaming draft", () => {
  const { records, order } = recordsOf([user("u1", "hi"), text("a1", "first answer"), user("u2", "more"), text("a2", "second")]);

  it("shares one build between callers with the same records", () => {
    expect(buildBaseItems(records, order, true)).toBe(buildBaseItems(records, order, true));
  });

  it("adds the draft to the last item and leaves every other item untouched", () => {
    const base = buildBaseItems(records, order, true);
    const draft = { messageId: "msg_live", blocks: [{ type: "text", text: "stream", done: false }] };
    const items = withDraft(base, draft);
    expect(items.slice(0, -1)).toEqual(base.items.slice(0, -1));
    items.slice(0, -1).forEach((it, i) => expect(it).toBe(base.items[i]));
    const last = items[items.length - 1] as Extract<Item, { kind: "assistant" }>;
    expect(last.streaming).toBe(true);
    expect(last.parts.at(-1)).toMatchObject({ kind: "text", text: "stream", streaming: true });
    // The stored item itself is not changed.
    const stored = base.items[base.items.length - 1] as Extract<Item, { kind: "assistant" }>;
    expect(stored.streaming).toBe(false);
    expect(stored.parts).toHaveLength(1);
  });

  it("returns the stored items as they are when there is no draft", () => {
    const base = buildBaseItems(records, order, false);
    expect(withDraft(base, null)).toBe(base.items);
  });
});

describe("keys while streaming", () => {
  it("a message keeps its row and part keys from draft to stored records", () => {
    const { records, order } = recordsOf([user("u1", "hi")]);
    const draft = { messageId: "msg_live", blocks: [{ type: "text", text: "Hello", done: true }] };
    const streaming = withDraft(buildBaseItems(records, order, true), draft);
    const live = streaming[streaming.length - 1] as Extract<Item, { kind: "assistant" }>;

    const stored = recordsOf([
      user("u1", "hi"),
      { type: "assistant", uuid: "a9", message: { id: "msg_live", model: "m", content: [{ type: "text", text: "Hello" }] } } as unknown as ChatRecord,
    ]);
    const done = buildItems(stored.records, stored.order, null, false);
    const final = done[done.length - 1] as Extract<Item, { kind: "assistant" }>;
    expect(final.key).toBe(live.key);
    expect(final.parts.map((p) => p.key)).toEqual(live.parts.map((p) => p.key));
  });

  it("parts of one message split over records number on", () => {
    const { records, order } = recordsOf([
      user("u1", "hi"),
      { type: "assistant", uuid: "a1", message: { id: "m1", model: "m", content: [{ type: "text", text: "one" }] } } as unknown as ChatRecord,
      { type: "assistant", uuid: "a2", message: { id: "m1", model: "m", content: [{ type: "text", text: "two" }] } } as unknown as ChatRecord,
    ]);
    const items = buildItems(records, order, null, false);
    const a = items[items.length - 1] as Extract<Item, { kind: "assistant" }>;
    expect(a.parts.map((p) => p.key)).toEqual(["m1:0", "m1:1"]);
  });
});

it("preserves literal protocol-like XML in user prompts", () => {
  const name = "<command-name>build</command-name>";
  const output = "<local-command-stdout>x</local-command-stdout> explain";
  const { records, order } = recordsOf([
    user("literal", name + " explain"),
    user("stdout", output),
    { ...user("native", name), turnId: "native" },
    { ...user("optimistic", name), optimistic: true },
    { ...user("agy", name), entrypoint: "antigravity" },
  ]);
  expect(buildItems(records, order, null, false).map((item) => item.kind === "user" && item.text))
    .toEqual([name + " explain", output, name, name, name]);
});
