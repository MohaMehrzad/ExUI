import { afterAll, beforeAll, describe, expect, it, vi } from "vitest";
import { socket } from "@/lib/ws";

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

  it.each(["this tab", "another tab"])("reattaches after reconnect finds a stopped session resumed in %s", (where) => {
    const sessionId = "offline";
    const handler = { onNotLive: vi.fn(), onEvent: vi.fn(), onSnapshot: vi.fn() };
    const unsubscribe = socket.subscribe(sessionId, handler, 15, 100);
    try {
      TestSocket.current.onclose();
      vi.advanceTimersByTime(1000);
      const ws = TestSocket.current;
      ws.onopen();
      expect(ws.sent).toEqual([{ type: "subscribe", sessionId, since: 15, epoch: 100 }]);
      ws.receive({ type: "not_live", sessionId });
      expect(handler.onNotLive).toHaveBeenCalledOnce();
      if (where === "this tab") {
        socket.resubscribe(sessionId);
        expect(ws.sent).toHaveLength(2);
      }
      ws.receive({ type: "live", status: { sessionId, state: "starting" } });
      expect(ws.sent.slice(1)).toEqual([{ type: "subscribe", sessionId, since: 0 }]);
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
      expect(ws.sent.slice(start)).toEqual([{ type: "subscribe", sessionId, since: 0 }]);
      const event = { type: "event", sessionId, seq: 1, epoch: 200, event: { type: "state", state: "idle" } };
      ws.receive(event);
      ws.receive(event);
      expect(handler.onEvent).toHaveBeenCalledTimes(2);
    } finally {
      unsubscribe();
    }
  });
});
