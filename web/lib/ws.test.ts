import { afterAll, beforeAll, describe, expect, it, vi } from "vitest";
import { socket, type Hello } from "@/lib/ws";
import { useApp } from "@/lib/store";

class TestSocket {
  static OPEN = 1;
  static current: TestSocket;
  readyState = TestSocket.OPEN;
  sent: unknown[] = [];
  onopen!: () => void;
  onclose!: () => void;
  onmessage!: (event: { data: string }) => void;
  constructor() {
    TestSocket.current = this;
  }
  send(data: string) {
    this.sent.push(JSON.parse(data));
  }
  receive(message: unknown) {
    this.onmessage({ data: JSON.stringify(message) });
  }
}

describe("session resubscription", () => {
  beforeAll(() => {
    vi.useFakeTimers();
    vi.stubGlobal("WebSocket", TestSocket);
    socket.start();
    TestSocket.current.onopen();
  });
  afterAll(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it("replaces the live set after a missed exit on reconnect, including an empty list", () => {
    const ws = TestSocket.current;
    const hello = ({ live }: Hello) => useApp.getState().replaceLive(live);
    socket.helloListeners.add(hello);
    try {
      ws.receive({ type: "hello", live: [{ sessionId: "old", state: "awaiting_input" }] });
      expect(useApp.getState().live.old?.state).toBe("awaiting_input");
      ws.receive({ type: "hello", live: [{ sessionId: "next", state: "running" }] });
      expect(Object.keys(useApp.getState().live)).toEqual(["next"]);
      ws.receive({ type: "hello", live: [] });
      expect(useApp.getState().live).toEqual({});
    } finally {
      socket.helloListeners.delete(hello);
    }
  });

  it("keeps the original snapshot request when the first greeting arrives", () => {
    const sessionId = "initial";
    const ws = TestSocket.current;
    const start = ws.sent.length;
    const stop = socket.subscribe(sessionId, { onNotLive: vi.fn(), onEvent: vi.fn(), onSnapshot: vi.fn() });
    try {
      ws.receive({ type: "hello", live: [{ sessionId, state: "running" }] });
      expect(ws.sent.slice(start)).toEqual([{ type: "subscribe", sessionId, subscriptionId: expect.any(Number) }]);
    } finally { stop(); }
  });

  it("reattaches an offline conversation listed in a replacement greeting after lag", () => {
    const sessionId = "returning-approval";
    const handler = { onNotLive: vi.fn(), onEvent: vi.fn(), onSnapshot: vi.fn() };
    const ws = TestSocket.current;
    const stop = socket.subscribe(sessionId, handler, 20, 100);
    try {
      ws.receive({ type: "not_live", sessionId });
      const n = ws.sent.length;
      const hello = { type: "hello", live: [{ sessionId, state: "awaiting_input" }] };
      ws.receive(hello);
      ws.receive(hello);
      expect(ws.sent.slice(n)).toEqual([{ type: "subscribe", sessionId, subscriptionId: expect.any(Number), since: 0 }]);
      ws.receive({ type: "snapshot", sessionId, snapshot: { startedAt: 101, lastSeq: 4, pending: [{ id: "restored" }] } });
      expect(handler.onSnapshot).toHaveBeenCalledOnce();
    } finally {
      stop();
    }
  });

  it("rejects delayed frames from an earlier visit on the same connection", () => {
    const ws = TestSocket.current;
    const sessionId = "returning";
    const handler = { onNotLive: vi.fn(), onEvent: vi.fn(), onSnapshot: vi.fn() };
    const first = socket.subscribe(sessionId, handler, 2, 100);
    const old = ws.sent.at(-1) as { subscriptionId: number };
    first();
    const stop = socket.subscribe(sessionId, handler, 4, 200);
    try {
      const current = ws.sent.at(-1) as { subscriptionId: number };
      expect(old.subscriptionId).not.toBe(current.subscriptionId);
      ws.receive({ ...old, type: "snapshot", snapshot: { startedAt: 100, lastSeq: 90 } });
      ws.receive({ ...old, type: "event", epoch: 100, seq: 91, event: { type: "exited" } });
      ws.receive({ ...old, type: "not_live" });
      ws.receive({ ...current, type: "snapshot", snapshot: { startedAt: 200, lastSeq: 3 } });
      expect(handler.onNotLive).not.toHaveBeenCalled();
      expect(handler.onSnapshot).not.toHaveBeenCalled();
      expect(handler.onEvent).not.toHaveBeenCalled();
      ws.receive({ ...current, type: "event", epoch: 200, seq: 5, event: { type: "state", state: "idle" } });
      expect(handler.onEvent).toHaveBeenCalledOnce();
    } finally {
      stop();
    }
  });

  it.each(["this tab", "another tab"])("reattaches after reconnect finds a stopped session resumed in %s", (where) => {
    const sessionId = "offline";
    const handler = { onNotLive: vi.fn(), onEvent: vi.fn(), onSnapshot: vi.fn() };
    const unsubscribe = socket.subscribe(sessionId, handler, 15, 100);
    try {
      TestSocket.current.onclose();
      vi.advanceTimersByTime(1000);
      const ws = TestSocket.current;
      ws.onopen();
      expect(ws.sent).toEqual([{ type: "subscribe", sessionId, subscriptionId: expect.any(Number), since: 15, epoch: 100 }]);
      ws.receive({ type: "not_live", sessionId });
      expect(handler.onNotLive).toHaveBeenCalledOnce();
      if (where === "this tab") {
        socket.resubscribe(sessionId);
        expect(ws.sent).toHaveLength(2);
      }
      ws.receive({ type: "live", status: { sessionId, state: "starting" } });
      expect(ws.sent.slice(1)).toEqual([{ type: "subscribe", sessionId, subscriptionId: expect.any(Number), since: 0 }]);
    } finally {
      unsubscribe();
    }
  });

  it.each(["before", "after", "without"])("reattaches when the session exits %s global exit status", (order) => {
    const ws = TestSocket.current;
    const sessionId = "exiting";
    const handler = { onNotLive: vi.fn(), onEvent: vi.fn(), onSnapshot: vi.fn() };
    const unsubscribe = socket.subscribe(sessionId, handler, 15, 100);
    try {
      const start = ws.sent.length;
      const globalExit = { type: "live", status: { sessionId, state: "exited" } };
      if (order === "after") ws.receive(globalExit);
      ws.receive({ type: "event", sessionId, seq: 16, epoch: 100, event: { type: "exited" } });
      if (order === "before") ws.receive(globalExit);
      ws.receive({ type: "live", status: { sessionId, state: "starting" } });
      expect(ws.sent.slice(start)).toEqual([{ type: "subscribe", sessionId, subscriptionId: expect.any(Number), since: 0 }]);
      const event = { type: "event", sessionId, seq: 1, epoch: 200, event: { type: "state", state: "idle" } };
      ws.receive(event);
      ws.receive(event);
      expect(handler.onEvent).toHaveBeenCalledTimes(2);
    } finally {
      unsubscribe();
    }
  });
});
