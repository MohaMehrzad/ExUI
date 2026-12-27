// One multiplexed WebSocket per tab. Reconnects with backoff and resubscribes each session from
// the last `seq` it saw, so nothing is lost across sleep, network changes or server restarts.
// `seq` restarts with every Codex process; `epoch` (the process start time) tells them apart.

import type { JobInfo, LiveStatus, SessionEvent, SessionSnapshot } from "@/lib/types";
import type { UsageReply } from "@/lib/control/queries";

export type ConnectionStatus = "connecting" | "open" | "closed";

export interface SessionHandler {
  onEvent(seq: number, event: SessionEvent, epoch: number): void;
  onSnapshot(snapshot: SessionSnapshot): void;
  onNotLive(): void;
}

export interface Hello {
  buildId: string;
  device: string;
  live: LiveStatus[];
}

type ServerMsg =
  | { type: "hello"; buildId: string; device: string; live: LiveStatus[] }
  | { type: "event"; sessionId: string; subscriptionId?: number; epoch: number; seq: number; event: SessionEvent }
  | { type: "snapshot"; sessionId: string; subscriptionId?: number; snapshot: SessionSnapshot }
  | { type: "not_live"; sessionId: string; subscriptionId?: number }
  | { type: "live"; status: LiveStatus }
  | { type: "sessions_changed"; ids: string[] }
  | { type: "config_changed"; topic: string }
  | { type: "usage"; usage: UsageReply }
  | { type: "job"; job: JobInfo }
  | { type: "pong" };

/** After sleep or a network change a socket can look open but be dead: a ping must come back this fast. */
const PONG_TIMEOUT_MS = 4000;

interface Sub {
  handler: SessionHandler;
  detached: boolean;
  subscriptionId: number;
  lastSeq: number | null;
  /** Epoch of `lastSeq`. */
  epoch: number | null;
}

// The session exit and sidebar status arrive on independent streams, in either order.
function clearCursor(sub: Sub) {
  sub.detached = true;
  sub.lastSeq = null;
  sub.epoch = null;
}

class Socket {
  private ws: WebSocket | null = null;
  private attempt = 0;
  private nextSubscription = 0;
  private timer: ReturnType<typeof setTimeout> | null = null;
  private subs = new Map<string, Sub>();
  private started = false;
  private pongTimer: ReturnType<typeof setTimeout> | null = null;
  status: ConnectionStatus = "closed";
  readonly statusListeners = new Set<(s: ConnectionStatus) => void>();
  readonly liveListeners = new Set<(s: LiveStatus) => void>();
  readonly changedListeners = new Set<(ids: string[]) => void>();
  readonly helloListeners = new Set<(h: Hello) => void>();
  /** Control Center data changed on the server ("settings", "mcp", "plugins", "resources", "all"…). */
  readonly configListeners = new Set<(topic: string) => void>();
  readonly usageListeners = new Set<(usage: UsageReply) => void>();
  readonly jobListeners = new Set<(job: JobInfo) => void>();

  start() {
    if (this.started || typeof window === "undefined") return;
    this.started = true;
    window.addEventListener("online", () => this.checkAlive());
    document.addEventListener("visibilitychange", () => {
      if (document.visibilityState === "visible") this.checkAlive();
    });
    this.connect();
  }

  private setStatus(s: ConnectionStatus) {
    this.status = s;
    this.statusListeners.forEach((l) => l(s));
  }

  /**
   * Back from sleep or a network change: a closed socket reconnects now; an "open" one must answer a
   * ping, or it is dropped and replaced (resubscribing resumes every session from its last seq).
   */
  private checkAlive() {
    if (this.status === "closed") return this.reconnectNow();
    const ws = this.ws;
    if (!ws || ws.readyState !== WebSocket.OPEN || this.pongTimer) return;
    ws.send(JSON.stringify({ type: "ping" }));
    this.pongTimer = setTimeout(() => {
      this.pongTimer = null;
      if (this.ws !== ws) return;
      // Detach first: a dead socket's close event can take minutes to arrive.
      this.ws = null;
      ws.close();
      this.setStatus("closed");
      this.reconnectNow();
    }, PONG_TIMEOUT_MS);
  }

  private reconnectNow() {
    if (this.timer) clearTimeout(this.timer);
    this.timer = null;
    this.attempt = 0;
    if (!this.ws || this.ws.readyState === WebSocket.CLOSED) this.connect();
  }

  private connect() {
    this.setStatus("connecting");
    const url = `${location.protocol === "https:" ? "wss" : "ws"}://${location.host}/api/ws`;
    const ws = new WebSocket(url);
    this.ws = ws;
    ws.onopen = () => {
      this.attempt = 0;
      this.setStatus("open");
      for (const [id, sub] of this.subs) this.sendSubscribe(id, sub.lastSeq, sub.epoch);
    };
    ws.onmessage = (e) => {
      if (this.ws === ws) this.dispatch(e.data as string);
    };
    ws.onclose = () => {
      if (this.ws !== ws) return;
      if (this.pongTimer) clearTimeout(this.pongTimer);
      this.pongTimer = null;
      this.ws = null;
      this.setStatus("closed");
      const delay = Math.min(10_000, 500 * 2 ** this.attempt) + Math.random() * 400;
      this.attempt += 1;
      this.timer = setTimeout(() => this.connect(), delay);
    };
    ws.onerror = () => ws.close();
  }

  private dispatch(raw: string) {
    let msg: ServerMsg;
    try {
      msg = JSON.parse(raw) as ServerMsg;
    } catch {
      return;
    }
    switch (msg.type) {
      case "hello":
        this.helloListeners.forEach((l) => l(msg));
        // A replacement greeting after server-side lag can be the only
        // indication that another tab reopened a conversation.
        for (const status of msg.live) {
          if (status.state !== "exited" && this.subs.get(status.sessionId)?.detached) this.resubscribe(status.sessionId);
        }
        break;
      case "event": {
        const sub = this.subs.get(msg.sessionId);
        if (!sub || (msg.subscriptionId != null && sub.subscriptionId !== msg.subscriptionId)) return;
        if (sub.lastSeq !== null && sub.epoch === msg.epoch && msg.seq <= sub.lastSeq) return;
        if (msg.event.type === "exited" || (msg.event.type === "state" && msg.event.state === "exited")) {
          clearCursor(sub);
        } else {
          sub.detached = false;
          sub.lastSeq = msg.seq;
          sub.epoch = msg.epoch;
        }
        sub.handler.onEvent(msg.seq, msg.event, msg.epoch);
        break;
      }
      case "snapshot": {
        const sub = this.subs.get(msg.sessionId);
        if (!sub || (msg.subscriptionId != null && sub.subscriptionId !== msg.subscriptionId)) return;
        if (sub.lastSeq !== null && sub.epoch === msg.snapshot.startedAt && msg.snapshot.lastSeq < sub.lastSeq) return;
        if (msg.snapshot.state === "exited") {
          clearCursor(sub);
        } else {
          sub.detached = false;
          sub.lastSeq = msg.snapshot.lastSeq;
          sub.epoch = msg.snapshot.startedAt;
        }
        sub.handler.onSnapshot(msg.snapshot);
        break;
      }
      case "not_live": {
        const sub = this.subs.get(msg.sessionId);
        if (!sub || (msg.subscriptionId != null && sub.subscriptionId !== msg.subscriptionId)) return;
        clearCursor(sub);
        sub.handler.onNotLive();
        break;
      }
      case "live": {
        this.liveListeners.forEach((l) => l(msg.status));
        // A watched session just became live (e.g. resumed from another tab): attach to it.
        const sub = this.subs.get(msg.status.sessionId);
        if (sub && msg.status.state === "exited") clearCursor(sub);
        else this.resubscribe(msg.status.sessionId);
        break;
      }
      case "sessions_changed":
        this.changedListeners.forEach((l) => l(msg.ids));
        break;
      case "config_changed":
        this.configListeners.forEach((l) => l(msg.topic));
        break;
      case "usage":
        this.usageListeners.forEach((l) => l(msg.usage));
        break;
      case "job":
        this.jobListeners.forEach((l) => l(msg.job));
        break;
      case "pong":
        if (this.pongTimer) clearTimeout(this.pongTimer);
        this.pongTimer = null;
        break;
    }
  }

  /** `since` 0 means "from the process's first event" and needs no epoch. */
  private sendSubscribe(sessionId: string, since: number | null, epoch: number | null) {
    if (this.ws?.readyState !== WebSocket.OPEN) return;
    // Without its epoch a `since` is meaningless: the server then sends a snapshot.
    const from = since === 0 ? { since } : since !== null && epoch !== null ? { since, epoch } : {};
    const sub = this.subs.get(sessionId);
    if (!sub) return;
    // Frames already on the wire can outlive a visit, even on one socket.
    sub.detached = false;
    sub.subscriptionId = ++this.nextSubscription;
    this.ws.send(JSON.stringify({ type: "subscribe", sessionId, subscriptionId: sub.subscriptionId, ...from }));
  }

  /**
   * Subscribes to a session's events. `since`: last seq already applied, from process `epoch`
   * (a snapshot's `lastSeq` and `startedAt`).
   */
  subscribe(sessionId: string, handler: SessionHandler, since: number | null = null, epoch: number | null = null): () => void {
    this.start();
    this.subs.set(sessionId, { handler, detached: false, lastSeq: since, epoch, subscriptionId: 0 });
    this.sendSubscribe(sessionId, since, epoch);
    return () => {
      if (this.subs.get(sessionId)?.handler !== handler) return;
      this.subs.delete(sessionId);
      if (this.ws?.readyState === WebSocket.OPEN) this.ws.send(JSON.stringify({ type: "unsubscribe", sessionId }));
    };
  }

  /** Re-attach (e.g. right after this tab resumed the session). */
  resubscribe(sessionId: string) {
    const sub = this.subs.get(sessionId);
    if (sub && sub.lastSeq === null) {
      sub.lastSeq = 0;
      this.sendSubscribe(sessionId, 0, null);
    }
  }
}

export const socket = new Socket();
