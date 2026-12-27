import { describe, expect, it } from "vitest";
import { buildItems } from "@/lib/conversation";
import { addOptimistic, applyCli, applyEvent, applyEvents, applySnapshot, emptySession, mergePage } from "@/lib/session-reducer";
import type { ChatRecord, SessionSnapshot, TranscriptPage } from "@/lib/types";

const page = (records: ChatRecord[], extra: Partial<TranscriptPage> = {}): TranscriptPage => ({
  records,
  hasMore: false,
  cursor: records[0]?.uuid ?? null,
  leafUuid: null,
  total: records.length,
  ...extra,
});
const user = (uuid: string, text: string): ChatRecord => ({ type: "user", uuid, message: { role: "user", content: text } });
const asst = (uuid: string, id: string, content: ChatRecord["message"] extends infer M ? (M extends { content: infer C } ? C : never) : never): ChatRecord => ({
  type: "assistant",
  uuid,
  message: { id, role: "assistant", content },
});
const ev = (type: string, extra: object = {}) => ({ type: "stream_event", parent_tool_use_id: null, uuid: crypto.randomUUID(), event: { type, ...extra } }) as never;

describe("session reducer", () => {
  it("streams a draft and hides blocks once the final message arrives", () => {
    let s = emptySession("s");
    s = applyCli(s, ev("message_start", { message: { id: "m1" } }));
    s = applyCli(s, ev("content_block_start", { index: 0, content_block: { type: "text", text: "" } }));
    s = applyCli(s, ev("content_block_delta", { index: 0, delta: { type: "text_delta", text: "Hel" } }));
    s = applyCli(s, ev("content_block_delta", { index: 0, delta: { type: "text_delta", text: "lo" } }));
    let items = buildItems(s.records, s.order, s.draft, true);
    expect(items).toHaveLength(1);
    expect(items[0]).toMatchObject({ kind: "assistant", streaming: true, parts: [{ kind: "text", text: "Hello", streaming: true }] });
    // The CLI sends the completed block as an assistant message before message_stop.
    s = applyCli(s, asst("a1", "m1", [{ type: "text", text: "Hello" }]) as never);
    items = buildItems(s.records, s.order, s.draft, true);
    expect(items).toHaveLength(1);
    expect(items[0]!.kind === "assistant" && items[0]!.parts).toHaveLength(1);
    s = applyCli(s, ev("message_stop"));
    expect(s.draft).toBeNull();
  });

  it("replaces the optimistic message when the CLI echoes it", () => {
    let s = addOptimistic(emptySession("s"), "u1", "hi", []);
    expect(s.records.u1!.optimistic).toBe(true);
    s = applyCli(s, { ...user("u1", "hi"), isReplay: true, timestamp: "t" } as never);
    expect(s.order).toEqual(["u1"]);
    expect(s.records.u1!.optimistic).toBe(false);
  });

  it("reconciles Codex turn IDs without losing identical messages or duplicating replays", () => {
    const echoed = { ...user("turn-1", "again"), clientUuid: "client-1", turnId: "turn-1" };
    const old = applyCli(emptySession("s"), user("turn-0", "again"));
    const optimistic = addOptimistic(old, "client-1", "again", []);
    const confirmed = applyCli(optimistic, echoed);
    expect(confirmed.order).toEqual(["turn-0", "turn-1"]);
    expect(confirmed.records["client-1"]).toBeUndefined();
    expect(addOptimistic(confirmed, "client-1", "again", [])).toBe(confirmed);
    expect(applyCli(confirmed, echoed).order).toEqual(confirmed.order);
  });

  it("keeps live records that are newer than the latest transcript page", () => {
    let s = mergePage(emptySession("s"), page([user("u1", "a"), asst("a1", "m1", [{ type: "text", text: "b" }])]), false);
    s = applyCli(s, user("u2", "live only") as never);
    s = mergePage(s, page([user("u1", "a"), asst("a1", "m1", [{ type: "text", text: "b" }])]), false);
    expect(s.order).toEqual(["u1", "a1", "u2"]);
  });

  it("prepends older pages without duplicates", () => {
    let s = mergePage(emptySession("s"), page([user("u3", "c")], { hasMore: true, cursor: "u3" }), false);
    s = mergePage(s, page([user("u1", "a"), user("u2", "b"), user("u3", "c")]), true);
    expect(s.order).toEqual(["u1", "u2", "u3"]);
    expect(s.hasMore).toBe(false);
  });

  it("restores stopped session settings only from the initial latest transcript page", () => {
    const history = page([], { model: "gpt-6.3-astra", effort: "ultra" });
    const empty = emptySession("s");
    expect(mergePage(empty, history, true)).toMatchObject({ model: null, effort: null });
    const offline = mergePage(empty, history, false);
    expect(offline).toMatchObject({ model: "gpt-6.3-astra", effort: "ultra" });
    const changed = { ...offline, effort: null };
    expect(mergePage(changed, history, false).effort).toBeNull();
    expect(mergePage(changed, history, true).effort).toBeNull();
  });

  it("keeps live settings when a stale history request returns", () => {
    const history = page([], { model: "gpt-6.3-astra", effort: "ultra" });
    const empty = emptySession("s");
    expect(mergePage({ ...empty, live: true }, history, false)).toMatchObject({ model: null, effort: null });
    const live = applyEvent(empty, { type: "cli", message: { type: "system", subtype: "init", model: "other", effort: null } });
    expect(mergePage(live, history, false)).toMatchObject({ model: "other", effort: null });
  });

  it("tracks pending inputs, queue and exit", () => {
    let s = emptySession("s");
    const input = { id: "r1", kind: "permission", toolName: "Bash" } as never;
    s = applyEvent(s, { type: "input_requested", input });
    expect(s.pending).toHaveLength(1);
    s = applyEvent(s, { type: "input_resolved", id: "r1", outcome: "allow", by: null });
    expect(s.pending).toHaveLength(0);
    s = applyEvent(s, { type: "exited", exit: { code: 1, signal: null, expected: false, stderrTail: "boom" } });
    expect(s).toMatchObject({ live: false, runState: "exited", exit: { stderrTail: "boom" } });
  });

  it("tracks live reasoning changes and clears the previous effort on model switches", () => {
    const init = (model: string, effort: string | null) => ({
      type: "cli" as const,
      message: { type: "system", subtype: "init", model, effort },
    });
    let s = applyEvent(emptySession("s"), init("gpt-6.3-astra", "ultra"));
    expect(s).toMatchObject({ model: "gpt-6.3-astra", effort: "ultra" });
    s = applyEvent(s, init("gpt-6.3-astra", null));
    expect(s.effort).toBeNull();
    s = applyEvent(s, init("gpt-6.3-astra", "persistent"));
    expect(s.effort).toBe("persistent");
    s = applyEvent(s, init("another-model", null));
    expect(s).toMatchObject({ model: "another-model", effort: null });
  });

  it("rebuilds the in-flight message and reasoning effort from a snapshot", () => {
    const snap = {
      sessionId: "s",
      cwd: "/x",
      state: "running",
      permissionMode: "plan",
      model: "m",
      title: "T",
      pending: [],
      queue: [],
      inflight: [ev("message_start", { message: { id: "m9" } }), ev("content_block_start", { index: 0, content_block: { type: "text" } }), ev("content_block_delta", { index: 0, delta: { type: "text_delta", text: "partial" } })],
      init: { effort: "ultra", slash_commands: ["compact"] },
      capabilities: null,
      cliVersion: null,
      lastResult: null,
      lastSeq: 42,
      startedAt: 0,
      turnStartedAt: 1,
      exit: null,
    } as unknown as SessionSnapshot;
    const s = applySnapshot(emptySession("s"), snap);
    expect(s.draft?.blocks[0]?.text).toBe("partial");
    expect(s.permissionMode).toBe("plan");
    expect(s.effort).toBe("ultra");
    expect(s.slashCommands).toEqual(["compact"]);
    expect(applySnapshot(s, { ...snap, init: { effort: null } }).effort).toBeNull();
    expect(applySnapshot(s, { ...snap, init: null }).effort).toBeNull();
  });

  it("applies each live event once, even when a revisit replays it", () => {
    const step = (uuid: string) =>
      ({ type: "cli", message: { ...asst(uuid, "m", [{ type: "text", text: "inner" }]), parent_tool_use_id: "toolu_1" } }) as never;
    const events = [
      { epoch: 1, seq: 1, event: step("x") },
      { epoch: 1, seq: 2, event: step("y") },
    ];
    let s = applyEvents(emptySession("s"), events);
    // Opening the session again subscribes from the first event: nothing doubles.
    s = applyEvents(s, events);
    expect(s.subagentSteps.toolu_1).toBe(2);
    // A resumed session is a new process: seq restarts at 1, and its events are new.
    s = applyEvents(s, [{ epoch: 2, seq: 1, event: step("z") }]);
    expect(s.subagentSteps.toolu_1).toBe(3);
    expect(s.applied).toEqual({ epoch: 2, seq: 1 });
  });

  it("restores finished worker counters exactly once at the snapshot boundary", () => {
    const snap = { startedAt: 1, lastSeq: 7, state: "idle", subagentSteps: { parent: 4 }, inflight: [], pending: [], queue: [] } as unknown as SessionSnapshot;
    let s = applySnapshot(emptySession("s"), snap);
    expect(s.subagentSteps).toEqual({ parent: 4 });
    const step = { type: "cli", message: { type: "assistant", parent_tool_use_id: "parent" } } as const;
    s = applyEvents(applySnapshot(s, snap), [{ epoch: 1, seq: 7, event: step }, { epoch: 1, seq: 8, event: step }]);
    expect(s.subagentSteps).toEqual({ parent: 5 });
    expect(applySnapshot(s, snap).subagentSteps).toEqual({ parent: 5 });
    expect(s.order).toEqual([]);
  });

  it("counts subagent steps under their Task call instead of rendering them", () => {
    let s = emptySession("s");
    s = applyCli(s, { ...asst("x", "m", [{ type: "text", text: "inner" }]), parent_tool_use_id: "toolu_1" } as never);
    expect(s.order).toHaveLength(0);
    expect(s.subagentSteps.toolu_1).toBe(1);
  });
});

describe("conversation items", () => {
  it("pairs tool calls with results and marks unfinished ones", () => {
    const records: Record<string, ChatRecord> = {
      u: user("u", "run it"),
      a: asst("a", "m", [{ type: "tool_use", id: "t1", name: "Bash", input: { command: "ls" } }, { type: "tool_use", id: "t2", name: "Read", input: { file_path: "/x" } }]),
      r: { type: "user", uuid: "r", message: { role: "user", content: [{ type: "tool_result", tool_use_id: "t1", content: "ok" }] } },
    };
    const items = buildItems(records, ["u", "a", "r"], null, false);
    const tools = items[1]!.kind === "assistant" ? items[1]!.parts : [];
    expect(tools.map((t) => (t.kind === "tool" ? t.status : null))).toEqual(["done", "stopped"]);
  });

  it("shows user markup with images and skips only internal context", () => {
    const image = { type: "image", source: { type: "base64", media_type: "image/png", data: "AA==" } };
    const prompt = { ...user("x", ""), message: { role: "user", content: [
      { type: "text", text: "<system-reminder>internal</system-reminder>" },
      { type: "text", text: "<p>valid</p>" }, image,
    ] } } as ChatRecord;
    const items = buildItems({ x: prompt, y: user("y", "<root/>") }, ["x", "y"], null, false);
    expect(items).toMatchObject([{ kind: "user", text: "<p>valid</p>", images: [image] }, { kind: "user", text: "<root/>" }]);
  });

  it("joins review to the first visible text and rejects delayed checkpoints", () => {
    const reply = { ...asst("answer", "answer", [
      { type: "thinking", thinking: "working" }, { type: "text", text: " " }, { type: "text", text: "workspace" },
    ]), turnId: "turn" };
    const team = { turnId: "turn", messageId: "answer", phase: "complete", answer: "review", revision: 1 };
    const final = { ...reply, team } as ChatRecord;
    const initial = mergePage(emptySession("s"), page([final]), false);
    for (const revision of [0, 1]) {
      const checkpoint = { ...reply, team: { ...team, revision, phase: "partial", answer: "" } } as ChatRecord;
      const s = mergePage(initial, page([checkpoint, checkpoint]), false);
      expect(s.order).toEqual(["answer"]);
      expect(buildItems(s.records, s.order, null, false)[0]).toMatchObject({
        kind: "assistant", parts: [{ kind: "thinking" }, { kind: "text", text: "review", original: "workspace" }],
      });
      const promoted = mergePage(mergePage(emptySession("s"), page([checkpoint]), false), page([final]), false);
      expect(promoted.records.answer?.team?.phase).toBe("complete");
    }
  });

  it("shows slash commands and their output, hides injected context", () => {
    const records: Record<string, ChatRecord> = {
      c: user("c", "<command-name>/cost</command-name><command-args></command-args>"),
      o: user("o", "<local-command-stdout>$0.12</local-command-stdout>"),
      x: user("x", "<system-reminder>internal</system-reminder>"),
      i: user("i", "[Request interrupted by user]"),
    };
    const items = buildItems(records, ["c", "o", "x", "i"], null, false);
    expect(items.map((i) => i.kind)).toEqual(["user", "notice", "notice"]);
    expect(items[0]).toMatchObject({ text: "/cost" });
    expect(items[2]).toMatchObject({ text: "Interrupted" });
  });
});
