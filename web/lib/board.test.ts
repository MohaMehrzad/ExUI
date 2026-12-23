import { describe, expect, it } from "vitest";
import { boardColumns, RECENT_MAX } from "@/lib/board";
import type { LiveStatus, SessionItem } from "@/lib/types";

const NOW = Date.parse("2026-12-08T12:00:00Z");
const item = (sessionId: string, hoursAgo: number, extra: Partial<SessionItem> = {}): SessionItem => ({
  pinned: false, archived: false, live: null, external: false, sessionId, cwd: "/p", title: sessionId, titleSource: "prompt",
  firstPrompt: null, createdAt: null, updatedAt: new Date(NOW - hoursAgo * 3600_000).toISOString(), gitBranch: null, version: null,
  entrypoint: null, leafUuid: null, messageCount: 1, costUsd: null, model: null, forkedFrom: null, size: 0, ...extra,
});
const live = (sessionId: string, state: LiveStatus["state"]): LiveStatus => ({ sessionId, cwd: "/p", state, title: null, pending: 0, kind: "chat" });
const ids = (cols: ReturnType<typeof boardColumns>, id: string) => cols.find((c) => c.id === id)!.cards.map((c) => c.session.sessionId);

describe("boardColumns", () => {
  it("sorts sessions by what they need from you", () => {
    const cols = boardColumns(
      [item("ask", 0), item("run", 0), item("term", 1, { external: true }), item("done", 5), item("old", 72)],
      { ask: live("ask", "awaiting_input"), run: live("run", "running") },
      NOW,
    );
    expect(ids(cols, "needs")).toEqual(["ask"]);
    expect(ids(cols, "working")).toEqual(["run"]);
    expect(ids(cols, "elsewhere")).toEqual(["term"]);
    expect(ids(cols, "recent")).toEqual(["done"]);
  });
  it("an idle live session counts as recently done; each session shows once", () => {
    const cols = boardColumns([item("a", 1), item("a", 1)], { a: live("a", "idle") }, NOW);
    expect(ids(cols, "recent")).toEqual(["a"]);
  });
  it("shows a live session the list doesn't have yet", () => {
    const cols = boardColumns([], { fresh: live("fresh", "awaiting_input"), probe: { ...live("probe", "running"), kind: "probe" } }, NOW);
    expect(ids(cols, "needs")).toEqual(["fresh"]);
    expect(ids(cols, "working")).toEqual([]);
  });
  it("caps the recent column", () => {
    const many = Array.from({ length: RECENT_MAX + 5 }, (_, i) => item(`s${i}`, 1));
    expect(ids(boardColumns(many, {}, NOW), "recent")).toHaveLength(RECENT_MAX);
  });
});
