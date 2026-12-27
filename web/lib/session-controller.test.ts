import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { api } from "@/lib/api";
import { buildItems } from "@/lib/conversation";
import { loadOlder, retryLoad, useSessionController } from "@/lib/session-controller";
import { plans, toolCalls } from "@/lib/session-insights";
import { addOptimistic, applyCli, applyEvent, applyEvents, applySnapshot, dismissNotice, emptySession, mergePage, posted, setNotLive } from "@/lib/session-reducer";
import { getSession, useSessions } from "@/lib/store";
import type { ChatRecord, SessionSnapshot, TranscriptPage } from "@/lib/types";
import { socket } from "@/lib/ws";

const user = (uuid: string): ChatRecord => ({ type: "user", uuid, message: { role: "user", content: uuid } });
const page = (records: ChatRecord[], more = false): TranscriptPage => ({
  records, cursor: records[0]?.uuid ?? null, leafUuid: records.at(-1)?.uuid ?? null, total: records.length + Number(more), hasMore: more,
});
const snap = (seq: number, model = "new", recent: unknown[] = []) => ({
  sessionId: "demo", cwd: "/example", state: "running", model, pending: [{ id: model }],
  queue: [], inflight: [], init: null, lastSeq: seq, startedAt: 91, recent,
} as unknown as SessionSnapshot);
const deferred = () => {
  let release!: (value: unknown) => void;
  const promise = new Promise((resolve) => { release = resolve; });
  return { promise, release };
};
const watch = () => renderHook(() => useSessionController("demo"));
const settle = () => act(async () => { await Promise.resolve(); });

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
  useSessions.setState({ sessions: {} });
});

describe("history synchronization", () => {
  it("removes a rolled-back tail and a replaced prefix while retaining only unconfirmed rows", () => {
    let s = mergePage(emptySession("demo"), page([user("old"), user("A"), user("B")]), false);
    s = applyCli(s, user("live"));
    s = addOptimistic(s, "pending", "new", []);
    s = mergePage(s, page([user("A")]), false);
    expect(s.order).toEqual(["A", "live", "pending"]);
    expect(s.records.B).toBeUndefined();
    expect(s.records.old).toBeUndefined();
    s = mergePage(s, page([user("A"), user("live"), { ...user("accepted"), clientUuid: "pending" }]), false);
    expect(s.order).toEqual(["A", "live", "accepted"]);
    expect(s.records.pending).toBeUndefined();
    s = mergePage(s, page([]), false);
    expect(s.records).toEqual({});
    expect(s.order).toEqual([]);
  });

  it("retires a never-persisted live row after an offline rollback and keeps an in-flight submission", () => {
    let s = mergePage(emptySession("demo"), page([user("a")]), false);
    s = applyCli(s, user("gone"));
    const images = [{ mediaType: "image/png", data: "raw" }];
    s = addOptimistic(s, "lost", "recover me", images);
    s = addOptimistic(s, "new", "still sending", [], "posting");
    s = setNotLive(s);
    expect(s.order).toContain("gone");
    s = mergePage(s, page([user("a")]), false);
    expect(s.order).toEqual(["a", "new"]);
    expect(s.deliveries.find((d) => d.uuid === "lost")).toMatchObject({ state: "unknown", images });
    s = posted(s, "new");
    s = applyCli(s, { ...user("echo"), clientUuid: "new" });
    expect(s.order).toEqual(["a", "echo"]);
    s = mergePage(s, page([user("a"), { ...user("accepted"), clientUuid: "lost" }, user("echo")]), false);
    expect(s.deliveries).toEqual([]);
  });

  it("handles a newer snapshot after the history request, before loading any older rows", () => {
    const rows = Array.from({ length: 151 }, (_, i) => user("u" + (i + 1)));
    const fresh = snap(155, "new", rows.map((message) => ({ type: "cli", message })));
    let s = applySnapshot(emptySession("demo"), snap(4));
    s = mergePage(s, page(rows.slice(1), true), false);
    s = applySnapshot(s, fresh);
    expect(s.order).toEqual(rows.slice(1).map((r) => r.uuid));
    s = mergePage(s, page(rows.slice(1), true), false);
    expect(s.order.at(-1)).toBe("u151");
    expect(s.order).toHaveLength(150);
    s = mergePage(s, page([rows[0]!]), true);
    expect(s.order).toEqual(rows.map((r) => r.uuid));
  });

  it("retires a cached live-only turn before a disjoint new page", () => {
    let s = applyCli(emptySession("demo"), user("old"));
    s = applySnapshot(s, snap(500));
    s = mergePage(s, page([user("now")], true), false);
    expect(s.order).toEqual(["now"]);
  });

  it.each(["/compact", "/review", "/review this change"])("settles %s without waiting for a missing echo", (cmd) => {
    const s = addOptimistic(emptySession("demo"), "req", cmd, []);
    const next = applyCli(s, { type: "command_lifecycle", uuid: "sig", command_uuid: "req", state: "started" });
    expect(next.order).toEqual([]);
    expect(next.deliveries).toEqual([]);
  });

  it("preserves a refused queued attachment once and never replays a dismissed error", () => {
    const images = [{ mediaType: "image/png", data: "raw" }];
    let s = addOptimistic(emptySession("demo"), "bad", "upload", images, "queued");
    const signals = [{ seq: 2, type: "cli", message: { type: "command_lifecycle", command_uuid: "bad", state: "cancelled" } },
      { seq: 3, type: "notice", level: "error", message: "refused" }];
    s = posted(applySnapshot(s, snap(3, "new", signals)), "bad");
    expect(s.deliveries).toEqual([{ uuid: "bad", text: "upload", images, state: "cancelled" }]);
    s = dismissNotice(s, s.notices[0]!.id);
    s = applySnapshot(s, snap(50, "new", signals));
    expect(s.notices).toEqual([]);
    expect(s.deliveries).toHaveLength(1);
  });

  it("repairs a complete 151-record replay using the earlier page without duplicate IDs", () => {
    const rows = Array.from({ length: 151 }, (_, i) => user("u" + (i + 1)));
    let s = mergePage(emptySession("demo"), page(rows.slice(1), true), false);
    for (const row of rows) s = applyCli(s, row);
    s = mergePage(s, page([rows[0]!]), true);
    s = mergePage(s, page(rows.slice(1), true), false);
    expect(s.order).toEqual(rows.map((r) => r.uuid));
    expect(s.hasMore).toBe(false);
    expect(s.cursor).toBe("u1");
  });

  it("rebuilds active records ahead of disk and consumes only the events after a returning snapshot", () => {
    const frames = [
      { type: "message_start", message: { id: "m" } },
      { type: "content_block_start", index: 0, content_block: { type: "text" } },
      ...["A", "B", "C"].map((text) => ({ type: "content_block_delta", index: 0, delta: { type: "text_delta", text } })),
    ].map((event) => ({ type: "stream_event", event }));
    const replay = frames.map((message, i) => ({ epoch: 91, seq: i + 1, event: { type: "cli" as const, message } }));
    const start = applyEvents(emptySession("demo"), replay.slice(0, 3));
    const snapshot = snap(4, "new", [{ type: "cli", message: user("prompt") }]);
    snapshot.inflight = frames.slice(0, 4);
    const current = applySnapshot(start, snapshot);
    expect(current.draft?.blocks[0]?.text).toBe("AB");
    const next = applyEvents(current, replay);
    expect(next.draft?.blocks[0]?.text).toBe("ABC");
    expect(next.order).toEqual(["prompt"]);
    expect(applySnapshot(next, snap(1, "old"))).toBe(next);
  });

  it("starts a young live session at its snapshot cursor, never at zero", async () => {
    const sub = vi.spyOn(socket, "subscribe").mockReturnValue(() => {});
    const rows = Array.from({ length: 151 }, (_, i) => user("u" + (i + 1)));
    const recent = rows.map((message) => ({ type: "cli", message }));
    vi.spyOn(api, "get").mockResolvedValueOnce({ snapshot: snap(151, "new", recent) })
      .mockResolvedValueOnce(page(rows.slice(1), true)).mockResolvedValueOnce(page(rows.slice(0, 1)));
    watch();
    await settle();
    expect(sub).toHaveBeenCalledWith("demo", expect.anything(), 151, 91);
    expect(getSession("demo").order).toEqual(rows.slice(1).map((r) => r.uuid));
    await loadOlder("demo");
    expect(getSession("demo").order).toEqual(rows.map((r) => r.uuid));
  });

  it.each(["detail", "transcript", "older"])("discards a previous visit's late %s response", async (stage) => {
    const sub = vi.spyOn(socket, "subscribe").mockReturnValue(() => {});
    const get = vi.spyOn(api, "get");
    const slow = deferred();
    if (stage !== "detail") get.mockResolvedValueOnce({ snapshot: snap(30, "earlier") });
    if (stage === "older") get.mockResolvedValueOnce(page([user("anchor")], true));
    get.mockImplementationOnce(() => slow.promise)
      .mockResolvedValueOnce({ snapshot: snap(40) }).mockResolvedValueOnce(page([user("anchor"), user("latest")], true));
    const first = watch();
    await settle();
    const old = stage === "older" ? loadOlder("demo") : null;
    const signal = get.mock.calls.at(-1)?.[1];
    first.unmount();
    expect(signal?.aborted).toBe(true);
    watch();
    await settle();
    await act(async () => {
      slow.release(stage === "detail" ? { snapshot: snap(100, "obsolete") } : page([user("obsolete")]));
      await slow.promise;
    });
    await old;
    expect(getSession("demo")).toMatchObject({ model: "new", pending: [{ id: "new" }], order: ["anchor", "latest"] });
    expect(sub.mock.calls.at(-1)?.slice(2)).toEqual([40, 91]);
  });

  it.each(["changed", "reconnect", "manual"])("keeps cached rows and recovers a failed visit via %s", async (via) => {
    vi.useFakeTimers();
    vi.spyOn(socket, "subscribe").mockReturnValue(() => {});
    useSessions.getState().update("demo", (s) => mergePage(s, page([user("cached")]), false));
    vi.spyOn(api, "get").mockRejectedValueOnce(new Error("temporary failure"))
      .mockResolvedValueOnce({ snapshot: null }).mockResolvedValueOnce(page([user("recovered")]));
    watch();
    await settle();
    expect(getSession("demo")).toMatchObject({ error: "temporary failure", order: ["cached"] });
    await act(async () => {
      if (via === "changed") socket.changedListeners.forEach((fn) => fn(["demo"]));
      if (via === "reconnect") socket.helloListeners.forEach((fn) => fn({ buildId: "test", device: "", live: [] }));
      if (via === "manual") await retryLoad("demo");
      await vi.advanceTimersByTimeAsync(1);
    });
    expect(getSession("demo")).toMatchObject({ error: null, order: ["recovered"] });
  });

  it("settles exactly the refused command and leaves another identical prompt alone", () => {
    let s = addOptimistic(emptySession("demo"), "bad", "hello", []);
    s = addOptimistic(s, "ok", "hello", []);
    s = applyEvent(s, { type: "cli", message: { type: "command_lifecycle", command_uuid: "bad", state: "cancelled" } });
    s = applyEvent(s, { type: "notice", level: "error", message: "denied" });
    s = mergePage(s, page([]), false);
    expect(s.order).toEqual(["ok"]);
    expect(s.records.bad).toBeUndefined();
    expect(s.notices.at(-1)?.message).toBe("denied");
  });

  it.each([false, true])("keeps an unfinished parallel tool in its turn while B finishes (cached %s)", (cached) => {
    const use = (uuid: string): ChatRecord => ({ type: "assistant", uuid, turnId: "u", message: {
      content: [{ type: "tool_use", id: uuid, name: "Read", input: { file_path: uuid } }],
    } });
    const result = (uuid: string): ChatRecord => ({ type: "user", uuid: uuid + "-result", turnId: "u", message: {
      content: [{ type: "tool_result", tool_use_id: uuid, content: "done" }],
    } });
    const saved = page([user("u"), use("B"), result("B")]);
    const recent = [user("u"), use("A"), use("B"), use("B"), result("B")].map((message) => ({ type: "cli", message }));
    let s = emptySession("demo");
    if (cached) s = mergePage(s, saved, false);
    const status = () => toolCalls(buildItems(s.records, s.order, null, true)).map((call) => [call.id, call.status]);
    for (let n = 1; n <= 2; n++) {
      s = applySnapshot(s, snap(n, "new", recent));
      s = mergePage(s, saved, false);
      expect(s.order).toEqual(["u", "A", "B", "B-result"]);
      expect(status()).toEqual([["A", "running"], ["B", "done"]]);
    }
    s = applyCli(s, result("A"));
    s = mergePage(s, saved, false);
    expect(status()).toEqual([["A", "done"], ["B", "done"]]);
    s = mergePage(s, page([user("u"), use("B"), result("B"), use("A"), result("A")]), false);
    expect(status()).toEqual([["B", "done"], ["A", "done"]]);
  });

  it("keeps a complete but unflushed pair without moving a loaded page boundary", () => {
    const tool = (uuid: string, turnId: string): ChatRecord => ({ type: "assistant", uuid, turnId, message: {
      content: [{ type: "tool_use", id: uuid, name: "Read", input: { file_path: uuid } }],
    } });
    const result: ChatRecord = { type: "user", uuid: "A-result", turnId: "u", message: {
      content: [{ type: "tool_result", tool_use_id: "A", content: "done" }],
    } };
    const saved = page([user("u"), tool("B","u")],true);
    const recent = [tool("outside","prior"),user("u"),tool("A","u"),result,tool("B","u")].map((message) => ({ type: "cli", message }));
    let s = mergePage(emptySession("demo"), saved, false);
    s = applySnapshot(s, snap(12, "new", recent));
    s = mergePage(s, saved, false);
    expect(s.order).toEqual(["u","A","A-result","B"]);
    expect(s.cursor).toBe("u");
    expect(toolCalls(buildItems(s.records,s.order,null,true)).map((c) => c.status)).toEqual(["done","running"]);
  });

  it("checks the gap before preserving earlier loaded history across a whole new live page", async () => {
    const rows = Array.from({ length: 451 }, (_, i) => user("u" + (i + 1)));
    const complete = mergePage(emptySession("demo"), page(rows.slice(0, 300)), false);
    useSessions.getState().update("demo", () => complete);
    vi.spyOn(socket, "subscribe").mockReturnValue(() => {});
    const get = vi.spyOn(api, "get").mockResolvedValueOnce({
      snapshot: snap(460, "new", rows.slice(300).map((message) => ({ type: "cli", message }))),
    }).mockResolvedValueOnce({ ...page(rows.slice(301), true), total: 451 })
      .mockResolvedValueOnce({ ...page(rows.slice(151,301), true), total: 451, leafUuid: "u451" });
    watch();
    await settle();
    expect(get.mock.calls.at(-1)?.[0]).toContain("before=u302");
    expect(getSession("demo").order).toEqual(rows.map((r) => r.uuid));
    expect(getSession("demo")).toMatchObject({ hasMore: false, cursor: "u1" });
  });

  it("replaces history when the older cursor has been rolled back", async () => {
    const rows = Array.from({ length: 300 }, (_, i) => user("u" + (i + 1)));
    vi.spyOn(socket, "subscribe").mockReturnValue(() => {});
    const get = vi.spyOn(api, "get").mockResolvedValueOnce({ snapshot: null })
      .mockResolvedValueOnce({ ...page(rows.slice(150), true), total: 300 })
      .mockResolvedValueOnce({ ...page(rows.slice(0,100)), cursorReset: true })
      .mockResolvedValueOnce({ snapshot: null }).mockResolvedValueOnce(page(rows.slice(0,100)));
    watch();
    await settle();
    await loadOlder("demo");
    expect(get).toHaveBeenCalledTimes(5);
    expect(getSession("demo").order).toEqual(rows.slice(0,100).map((r) => r.uuid));
    expect(getSession("demo").records.u300).toBeUndefined();
  });

  it("ends load-all when the visit disappears mid-page", async () => {
    vi.spyOn(socket, "subscribe").mockReturnValue(() => {});
    const slow = deferred();
    const get = vi.spyOn(api, "get").mockResolvedValueOnce({ snapshot: null })
      .mockResolvedValueOnce(page([user("anchor")], true)).mockImplementationOnce(() => slow.promise);
    const visit = watch();
    await settle();
    const loading = loadOlder("demo");
    visit.unmount();
    slow.release(page([user("earlier")], true));
    expect(await loading).toBe(false);
    expect(await loadOlder("demo")).toBe(false);
    expect(get).toHaveBeenCalledTimes(3);
  });

  it("recovers only unacknowledged submissions from the previous process", () => {
    let s = applySnapshot(emptySession("demo"), snap(27));
    s = addOptimistic(s, "old", "unsent", []);
    s = posted(addOptimistic(s, "queued", "also unsent", [], "queued"), "queued");
    s = addOptimistic(s, "posting", "new send", [], "posting");
    s = addOptimistic(s, "known", "visible", []);
    s = addOptimistic(s, "waiting", "in queue", []);
    s = applySnapshot(s, { ...snap(2, "new", [{ type: "cli", message: { ...user("echo"), clientUuid: "known" } }]), startedAt: 92,
      queue: [{ uuid: "waiting", state: "queued", preview: "in queue" }] });
    expect(s.deliveries.map((d) => [d.uuid, d.state]).sort()).toEqual([
      ["old", "unknown"], ["posting", "posting"], ["queued", "unknown"], ["waiting", "accepted"],
    ]);
    expect(s.order).toEqual(["posting", "waiting", "echo"]);
    s = mergePage(s, page([{ ...user("saved"), clientUuid: "old" }]), false);
    expect(s.deliveries.some((d) => d.uuid === "old")).toBe(false);
  });

  it("retires remote preflight placeholders after returning during a later solo turn", () => {
    const run = { clientUuid: "other-tab", turnId: null, prompt: "remote", finishedAt: null } as never;
    let s = applySnapshot(emptySession("demo"), { ...snap(15), team:run });
    expect(s.order).toEqual(["other-tab"]);
    s = applySnapshot(s, { ...snap(16), team:run });
    expect(s.order).toEqual(["other-tab"]);
    s = applySnapshot(s, snap(42, "next", [{ type:"cli", message:user("solo") }]));
    s = mergePage(s, page([user("injected"), user("solo")]), false);
    expect(s.order).toEqual(["injected", "solo"]);
    expect(s.deliveries).toEqual([]);
  });

  it("keeps a rejected plan resolved while another request or turn is active", () => {
    const plan: ChatRecord = { type: "assistant", uuid: "one", turnId: "t", message: {
      content: [{ type: "tool_use", name: "ExitPlanMode", id: "plan", input: { plan: "draft" } }],
    } };
    let s = applyCli(emptySession("demo"), plan);
    const status = () => plans(toolCalls(buildItems(s.records, s.order, null, true)), s.pending)[0]?.status;
    expect(status()).toBe("stopped");
    s = applyEvent(s, { type: "input_requested", input: { id: "ask", kind: "plan", toolUseId: "plan" } as never });
    expect(status()).toBe("awaiting");
    expect(toolCalls(buildItems(s.records, s.order, null, true, s.pending))[0]?.status).toBe("running");
    s = applyEvent(s, { type: "input_resolved", id: "ask", outcome: "deny", by: null });
    s = mergePage(s, page([plan, user("next")]), false);
    s = applyEvent(s, { type: "input_requested", input: { id: "ask2", kind: "plan", toolUseId: "other" } as never });
    expect(status()).toBe("rejected");
  });
});
