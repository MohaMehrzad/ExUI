"use client";

// Loads a session (summary + latest transcript page), attaches to its live stream, batches
// events once per animation frame, and exposes the actions the UI needs.

import { useEffect } from "react";
import { ApiError, api, qs } from "@/lib/api";
import {
  addOptimistic,
  applyEvents,
  applySnapshot,
  mergePage,
  removeOptimistic,
  setNotLive,
  withNotice,
  type SeqEvent,
  type SessionState,
} from "@/lib/session-reducer";
import { getSession, useSessions } from "@/lib/store";
import type { ImageInput, LaunchOptions, SessionDetail, StartedSession, TeamOptions, TranscriptPage } from "@/lib/types";
import { errorMessage } from "@/lib/toast";
import { socket } from "@/lib/ws";

const PAGE = 150;
/** Sessions with at most this many events are replayed from the start when opened. */
const REPLAY_FROM_START_MAX = 3000;

function update(id: string, fn: (s: SessionState) => SessionState) {
  useSessions.getState().update(id, fn);
}

async function loadLatest(id: string) {
  const page = await api.get<TranscriptPage>(`/api/sessions/${id}/messages${qs({ limit: PAGE })}`);
  update(id, (s) => mergePage(s, page, false));
}

const refetchTimers = new Map<string, ReturnType<typeof setTimeout>>();
/** The CLI writes its transcript shortly after streaming; reconcile once things settle. */
function scheduleRefetch(id: string, delay = 400) {
  clearTimeout(refetchTimers.get(id));
  refetchTimers.set(
    id,
    setTimeout(() => {
      refetchTimers.delete(id);
      loadLatest(id).catch(() => {});
    }, delay),
  );
}

export function useSessionController(id: string | null) {
  useEffect(() => {
    if (!id) return;
    let cancelled = false;
    let queue: SeqEvent[] = [];
    let frame = 0;
    const flush = () => {
      frame = 0;
      const events = queue;
      queue = [];
      update(id, (s) => applyEvents(s, events));
      if (events.some(({ event }) => event.type === "turn_result" || event.type === "exited")) scheduleRefetch(id);
    };

    // Apply older events before an authoritative snapshot or disconnect.
    const flushPending = () => {
      if (frame) cancelAnimationFrame(frame);
      if (queue.length) flush();
      frame = 0;
    };

    const subscribe = (since: number | null, epoch: number | null) =>
      socket.subscribe(
        id,
        {
          onEvent: (seq, event, epoch) => {
            queue.push({ epoch, seq, event });
            if (!frame) frame = requestAnimationFrame(flush);
          },
          // A snapshot instead of a replay means events were missed (the tab slept, the socket
          // dropped, Codex restarted): the finished messages are in the transcript, so reload it.
          onSnapshot: (snap) => {
            flushPending();
            update(id, (s) => applySnapshot(s, snap));
            if (isLoaded(id)) scheduleRefetch(id, 0);
          },
          onNotLive: () => {
            flushPending();
            update(id, setNotLive);
            if (isLoaded(id)) scheduleRefetch(id, 0);
          },
        },
        since,
        epoch,
      );

    // Live tail: a session Codex runs elsewhere (your terminal) isn't streamed to this page,
    // but its transcript file changes; the index says so and the page reloads the latest messages.
    const onChanged = (ids: string[]) => {
      // An empty list means "something changed" (the periodic reconcile): check this one too.
      if (ids.length > 0 && !ids.includes(id)) return;
      const s = getSession(id);
      if (!s.live && s.loaded && !s.error) scheduleRefetch(id, 0);
    };
    socket.changedListeners.add(onChanged);

    let unsubscribe: (() => void) | null = null;
    (async () => {
      try {
        const detail = await loadDetail(id);
        if (cancelled) return;
        await loadLatest(id);
        if (cancelled) return;
        // Replay a young session from its first event (cheap, and covers the first prompt and
        // output that happened before this page loaded); attach long sessions at the snapshot.
        // Events this view already applied are skipped (`applyEvents`).
        const snap = detail.snapshot;
        if (!snap) unsubscribe = subscribe(null, null);
        else if (snap.lastSeq <= REPLAY_FROM_START_MAX) unsubscribe = subscribe(0, null);
        else unsubscribe = subscribe(snap.lastSeq, snap.startedAt);
      } catch (e) {
        if (cancelled) return;
        update(id, (s) => ({ ...s, loaded: true, error: errorMessage(e) }));
        unsubscribe = subscribe(null, null);
      }
    })();
    return () => {
      cancelled = true;
      if (frame) cancelAnimationFrame(frame);
      socket.changedListeners.delete(onChanged);
      unsubscribe?.();
    };
  }, [id]);
}

/** The first load worked: later resyncs can top it up (before that, the first load covers them). */
function isLoaded(id: string): boolean {
  const s = getSession(id);
  return s.loaded && !s.error;
}

async function loadDetail(id: string) {
  const detail = await api.get<SessionDetail>(`/api/sessions/${id}`);
  update(id, (s) => {
    let next: SessionState = { ...s, title: detail.summary?.title ?? detail.snapshot?.title ?? s.title };
    if (detail.snapshot) next = applySnapshot(next, detail.snapshot);
    return next;
  });
  return detail;
}

/** Loads a session again after its first load failed (the transcript's Retry button). */
export async function retryLoad(id: string) {
  update(id, (s) => ({ ...s, error: null, loaded: false }));
  try {
    await loadDetail(id);
    await loadLatest(id);
    // It may have become live meanwhile: attach from its first event (already-applied ones are skipped).
    socket.resubscribe(id);
  } catch (e) {
    update(id, (s) => ({ ...s, loaded: true, error: errorMessage(e) }));
  }
}

export async function loadOlder(id: string) {
  const s = getSession(id);
  if (!s.hasMore || !s.cursor) return;
  const page = await api.get<TranscriptPage>(`/api/sessions/${id}/messages${qs({ before: s.cursor, limit: PAGE })}`);
  update(id, (st) => mergePage(st, page, true));
}

export interface Outgoing {
  text: string;
  images: ImageInput[];
}

/** The folder must be trusted before Codex can start there (the caller shows the trust prompt). */
export const isUntrustedFolder = (e: unknown) => e instanceof ApiError && e.code === "untrusted_folder";

/**
 * Sends a message (resuming the session if needed). Queues it when Codex is busy.
 * `trustFolder`: the user said yes to the trust prompt for the session's folder.
 */
export async function sendMessage(id: string, msg: Outgoing, opts: { now?: boolean; options?: LaunchOptions; trustFolder?: boolean; team?: TeamOptions } = {}) {
  const uuid = crypto.randomUUID();
  const s = getSession(id);
  const busy = s.runState === "running" || s.runState === "awaiting_input";
  if (!busy) update(id, (st) => addOptimistic(st, uuid, msg.text, msg.images.map((i) => ({ mediaType: i.mediaType, data: i.data }))));
  try {
    await api.post<StartedSession>(`/api/sessions/${id}/messages`, {
      text: msg.text,
      images: msg.images,
      uuid,
      priority: busy ? (opts.now ? "now" : "next") : undefined,
      options: opts.options,
      team: opts.team,
      trustFolder: opts.trustFolder ?? false,
    });
    if (!s.live) socket.resubscribe(id);
  } catch (e) {
    // The trust prompt explains an untrusted folder; any other failure becomes a notice.
    update(id, (st) => (isUntrustedFolder(e) ? removeOptimistic(st, uuid) : withNotice(removeOptimistic(st, uuid), "error", errorMessage(e))));
    throw e;
  }
}

export async function answer(id: string, inputId: string, response: Record<string, unknown>, thenMode?: string) {
  try {
    await api.post(`/api/sessions/${id}/answer`, { inputId, response, thenMode: thenMode ?? null });
  } catch (e) {
    update(id, (st) => withNotice(st, "error", errorMessage(e)));
  }
}

export async function control<T = unknown>(id: string, subtype: string, body: Record<string, unknown> = {}): Promise<T> {
  return api.post<T>(`/api/sessions/${id}/control`, { subtype, body });
}

export async function interrupt(id: string) {
  try {
    await control(id, "interrupt", {});
  } catch (e) {
    update(id, (st) => withNotice(st, "error", errorMessage(e)));
  }
}

export async function setMode(id: string, mode: string) {
  const s = getSession(id);
  if (!s.live) {
    update(id, (st) => ({ ...st, permissionMode: mode }));
    return;
  }
  await control(id, "set_permission_mode", { mode });
}

export async function setModel(id: string, model: string) {
  const s = getSession(id);
  if (!s.live) {
    update(id, (st) => ({ ...st, model, effort: null }));
    return;
  }
  await control(id, "set_model", { model });
}

export async function setEffort(id: string, effort: string | null) {
  if (!getSession(id).live) {
    update(id, (st) => ({ ...st, effort }));
    return;
  }
  await control(id, "set_effort", { effort });
}

export async function cancelQueued(id: string, uuid: string) {
  await control(id, "cancel_async_message", { message_uuid: uuid });
}

export function dismiss(id: string, noticeId: number) {
  update(id, (s) => ({ ...s, notices: s.notices.filter((n) => n.id !== noticeId) }));
}
