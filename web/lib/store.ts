import { useRef } from "react";
import { create } from "zustand";
import type { Capability, LiveStatus, MeResponse } from "@/lib/types";
import type { ConnectionStatus } from "@/lib/ws";
import { emptySession, type SessionState } from "@/lib/session-reducer";

interface AppState {
  me: MeResponse | null;
  connection: ConnectionStatus;
  /** Build id the page was loaded with; a different one from the server means "reload". */
  loadedBuildId: string | null;
  serverBuildId: string | null;
  live: Record<string, LiveStatus>;
  paletteOpen: boolean;
  setMe(me: MeResponse | null): void;
  setConnection(c: ConnectionStatus): void;
  setServerBuild(id: string): void;
  replaceLive(snapshot: LiveStatus[]): void;
  setLive(s: LiveStatus): void;
  setPalette(open: boolean): void;
}

export const useApp = create<AppState>((set) => ({
  me: null,
  connection: "connecting",
  loadedBuildId: null,
  serverBuildId: null,
  live: {},
  paletteOpen: false,
  setMe: (me) => set((s) => ({ me, loadedBuildId: s.loadedBuildId ?? me?.buildId ?? null })),
  setConnection: (connection) => set({ connection }),
  setServerBuild: (id) => set((s) => ({ serverBuildId: id, loadedBuildId: s.loadedBuildId ?? id })),
  replaceLive: (snapshot) => set({ live: Object.fromEntries(snapshot.filter((st) => st.state !== "exited").map((st) => [st.sessionId, st])) }),
  setLive: (st) =>
    set((s) => {
      const live = { ...s.live };
      if (st.state === "exited") delete live[st.sessionId];
      else live[st.sessionId] = st;
      return { live };
    }),
  setPalette: (paletteOpen) => set({ paletteOpen }),
}));

/**
 * Whether this device may do `cap` (the server's access policy, from `/api/auth/me`). Until
 * that has loaded, nothing is hidden: the server enforces the policy either way.
 */
export function useCan(cap: Capability): boolean {
  return useApp((s) => !s.me || s.me.can.includes(cap));
}

interface SessionsState {
  sessions: Record<string, SessionState>;
  update(id: string, fn: (s: SessionState) => SessionState): void;
}

export const useSessions = create<SessionsState>((set) => ({
  sessions: {},
  update: (id, fn) =>
    set((st) => {
      const cur = st.sessions[id] ?? emptySession(id);
      const next = fn(cur);
      return next === cur ? st : { sessions: { ...st.sessions, [id]: next } };
    }),
}));

export function getSession(id: string): SessionState {
  return useSessions.getState().sessions[id] ?? emptySession(id);
}

/** Fields that change with every streamed token; most of the session page doesn't show them. */
const STREAMING_FIELDS = new Set<string>(["draft", "thinkingTokens"]);

/** Equal in everything but the streaming fields (one reducer shape, so the same keys). */
export function sameApartFromStreaming(a: SessionState, b: SessionState): boolean {
  for (const k of Object.keys(b) as (keyof SessionState)[]) {
    if (!STREAMING_FIELDS.has(k) && a[k] !== b[k]) return false;
  }
  return true;
}

/**
 * The session for parts of the page that don't show the streaming draft (header, composer, cards,
 * panel): it keeps its identity while only the draft changes, so they don't re-render per token.
 * The transcript subscribes to the full session itself.
 */
export function useSessionSettled(id: string): SessionState | undefined {
  const last = useRef<SessionState | undefined>(undefined);
  return useSessions((st) => {
    const next = st.sessions[id];
    const prev = last.current;
    if (prev && next && prev !== next && sameApartFromStreaming(prev, next)) return prev;
    last.current = next;
    return next;
  });
}

/** Sessions kept in memory besides the one on screen; older ones reload from the server when opened. */
const KEEP_SESSIONS = 8;
/** When each session was last on screen (a counter, so two views in the same millisecond still order). */
const viewedAt = new Map<string, number>();
let viewClock = 0;

/** Notes that `id` is on screen and forgets the sessions viewed longest ago (their records can be big). */
export function markViewed(id: string) {
  viewedAt.set(id, ++viewClock);
  const { sessions } = useSessions.getState();
  const ids = Object.keys(sessions);
  if (ids.length <= KEEP_SESSIONS + 1) return;
  const stale = ids
    .filter((x) => x !== id)
    .sort((a, b) => (viewedAt.get(a) ?? 0) - (viewedAt.get(b) ?? 0))
    .slice(0, ids.length - (KEEP_SESSIONS + 1));
  forgetSessions(stale);
}

export function forgetSessions(ids: Iterable<string>) {
  useSessions.setState((st) => {
    const kept = { ...st.sessions };
    for (const x of ids) {
      delete kept[x];
      viewedAt.delete(x);
    }
    return { sessions: kept };
  });
}
