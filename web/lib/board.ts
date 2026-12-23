// Mission Control: every session by what it needs from you. Pure, so the grouping is tested.

import type { LiveStatus, SessionItem } from "@/lib/types";

export type ColumnId = "needs" | "working" | "elsewhere" | "recent";

export interface BoardCard {
  session: SessionItem;
  live: LiveStatus | null;
}

export interface BoardColumn {
  id: ColumnId;
  title: string;
  /** What the column means, for the empty state. */
  empty: string;
  cards: BoardCard[];
}

/** "Recently done" looks back this far, and shows at most this many. */
export const RECENT_WINDOW_MS = 48 * 3600_000;
export const RECENT_MAX = 12;

/** A list entry for a live session that isn't indexed yet. */
function fromLive(l: LiveStatus): SessionItem {
  return {
    pinned: false,
    archived: false,
    live: l,
    external: false,
    sessionId: l.sessionId,
    cwd: l.cwd,
    title: l.title ?? "New session",
    titleSource: "none",
    firstPrompt: null,
    createdAt: null,
    updatedAt: null,
    gitBranch: null,
    version: null,
    entrypoint: null,
    leafUuid: null,
    messageCount: 0,
    costUsd: null,
    model: null,
    forkedFrom: null,
    size: 0,
  };
}

export function boardColumns(sessions: SessionItem[], live: Record<string, LiveStatus>, now = Date.now()): BoardColumn[] {
  const needs: BoardCard[] = [];
  const working: BoardCard[] = [];
  const elsewhere: BoardCard[] = [];
  const recent: BoardCard[] = [];
  const seen = new Set<string>();
  for (const s of sessions) {
    if (seen.has(s.sessionId)) continue;
    seen.add(s.sessionId);
    const l = live[s.sessionId] ?? s.live ?? null;
    const card = { session: s, live: l };
    if (l?.state === "awaiting_input") needs.push(card);
    else if (l && (l.state === "running" || l.state === "starting")) working.push(card);
    else if (s.external) elsewhere.push(card);
    else if (recent.length < RECENT_MAX && s.updatedAt && now - Date.parse(s.updatedAt) <= RECENT_WINDOW_MS) recent.push(card);
  }
  // Live sessions the list doesn't have yet (just started, not indexed) still belong on the board.
  for (const l of Object.values(live)) {
    if (seen.has(l.sessionId) || l.kind !== "chat") continue;
    const card = { session: fromLive(l), live: l };
    if (l.state === "awaiting_input") needs.push(card);
    else if (l.state === "running" || l.state === "starting") working.push(card);
  }
  return [
    { id: "needs", title: "Needs you", empty: "Nothing is waiting for an answer.", cards: needs },
    { id: "working", title: "Working", empty: "Codex isn't working on anything right now.", cards: working },
    { id: "elsewhere", title: "In your terminal", empty: "No sessions running in a terminal.", cards: elsewhere },
    { id: "recent", title: "Recently done", empty: "Nothing from the last two days.", cards: recent },
  ];
}
