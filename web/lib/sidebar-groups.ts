// How the sidebar arranges sessions: the busy ones first, then by folder (pinned folders first,
// then the most recently active). Each session is listed once. ⌃1–9 numbers the same rows, so the
// keys open what you see.

import { basename } from "@/lib/format";
import type { LiveStatus, SessionItem, Workspace } from "@/lib/types";

/** Sessions a folder shows before "Show N more". */
export const COLLAPSED_COUNT = 4;

export interface SessionGroup {
  cwd: string;
  name: string;
  pinned: boolean;
  sessions: SessionItem[];
  latest: string;
}

const BUSY = new Set(["running", "awaiting_input", "starting"]);

export function groupSessions(
  list: SessionItem[],
  workspaces: Workspace[] | undefined,
  live: Record<string, LiveStatus>,
): { active: SessionItem[]; groups: SessionGroup[] } {
  const pinnedFolders = new Set((workspaces ?? []).filter((w) => w.pinned).map((w) => w.path));
  // "Active" = needs attention or is busy (idle processes kept warm are not interesting). Those rows
  // show once, up there; their folder lists the rest.
  const active = list.filter((s) => BUSY.has(live[s.sessionId]?.state ?? "") || s.external);
  // Waiting for you first: those need an answer, the rest are just working.
  active.sort((a, b) => Number(live[b.sessionId]?.state === "awaiting_input") - Number(live[a.sessionId]?.state === "awaiting_input"));
  const shownAbove = new Set(active.map((s) => s.sessionId));
  const byCwd = new Map<string, SessionGroup>();
  for (const s of list) {
    const cwd = s.cwd ?? "(unknown folder)";
    let g = byCwd.get(cwd);
    if (!g) {
      g = { cwd, name: basename(cwd), pinned: pinnedFolders.has(cwd), sessions: [], latest: "" };
      byCwd.set(cwd, g);
    }
    // The folder's place in the list counts its active sessions too, so it doesn't jump around.
    if ((s.updatedAt ?? "") > g.latest) g.latest = s.updatedAt ?? "";
    if (!shownAbove.has(s.sessionId)) g.sessions.push(s);
  }
  const groups = [...byCwd.values()]
    .filter((g) => g.sessions.length > 0)
    .sort((a, b) => Number(b.pinned) - Number(a.pinned) || b.latest.localeCompare(a.latest));
  // Two folders with the same name: add the parent folder to tell them apart.
  const counts = new Map<string, number>();
  for (const g of groups) counts.set(g.name, (counts.get(g.name) ?? 0) + 1);
  for (const g of groups) if ((counts.get(g.name) ?? 0) > 1) g.name = `${basename(g.cwd.replace(/\/[^/]+\/?$/, ""))}/${g.name}`;
  return { active, groups };
}

/** The first nine sessions as the sidebar lists them (each once): what ⌃1–9 open. */
export function numberedSessions(active: SessionItem[], groups: SessionGroup[]): SessionItem[] {
  const out: SessionItem[] = [];
  const seen = new Set<string>();
  const add = (s: SessionItem) => {
    if (out.length < 9 && !seen.has(s.sessionId)) {
      seen.add(s.sessionId);
      out.push(s);
    }
  };
  active.forEach(add);
  for (const g of groups) g.sessions.slice(0, COLLAPSED_COUNT).forEach(add);
  return out;
}
