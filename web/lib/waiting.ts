// Sessions that wait for you (a permission, a question, a plan), across every session: what the
// "Needs you" chip, the W key, the palette, the phone's menu button and the app badge show.

import { useMemo } from "react";
import { basename } from "@/lib/format";
import { useSessionsList } from "@/lib/queries";
import { useApp } from "@/lib/store";
import type { LiveStatus } from "@/lib/types";

/** Live sessions waiting for input, in a stable order (by session id). */
export function waitingSessions(live: Record<string, LiveStatus>): LiveStatus[] {
  return Object.values(live)
    .filter((l) => l.state === "awaiting_input")
    .sort((a, b) => a.sessionId.localeCompare(b.sessionId));
}

export function useWaiting(): LiveStatus[] {
  const live = useApp((s) => s.live);
  return useMemo(() => waitingSessions(live), [live]);
}

/**
 * A name for a waiting session: its live title, else what the session list calls it (the first
 * prompt, before Codex has named it), else its folder.
 */
export function useWaitingTitle(): (w: LiveStatus) => string {
  const { data: sessions } = useSessionsList();
  return (w) => w.title ?? sessions?.find((s) => s.sessionId === w.sessionId)?.title ?? `A session in ${basename(w.cwd)}`;
}

/** The waiting session to go to from `current`: the next one after it (wrapping), else the first. */
export function nextWaiting(waiting: LiveStatus[], current: string | null): LiveStatus | null {
  const others = waiting.filter((w) => w.sessionId !== current);
  if (!others.length) return null;
  const i = waiting.findIndex((w) => w.sessionId === current);
  if (i < 0) return others[0]!;
  return waiting.slice(i + 1).find((w) => w.sessionId !== current) ?? others[0]!;
}
