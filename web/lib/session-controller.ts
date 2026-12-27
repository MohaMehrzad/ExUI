"use client";

// Loads a session (summary + latest transcript page), attaches to its live stream, batches
// events once per animation frame, and exposes the actions the UI needs.

import { useEffect } from "react";
import { ApiError, api, qs, uncertainWrite } from "@/lib/api";
import {
  addOptimistic,
  applyEvents,
  applySnapshot,
  mergePage,
  posted,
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
interface Visit {
  reload(): Promise<void>;
  refresh(delay?: number): void;
  lifetime: AbortController;
  generation: number;
}

const visits = new Map<string, Visit>();

function update(id: string, fn: (s: SessionState) => SessionState) {
  useSessions.getState().update(id, fn);
}

export function useSessionController(id: string | null) {
  useEffect(() => {
    if (!id) return;
    let request: AbortController | null = null;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let unsubscribe: (() => void) | null = null;
    let pendingRefresh = false;
    let queue: SeqEvent[] = [];
    let frame = 0;
    const lifetime = new AbortController();
    const current = () => visits.get(id) === visit && !lifetime.signal.aborted;

    const refresh = (delay = 400) => {
      clearTimeout(timer);
      timer = setTimeout(() => {
        if (!current()) return;
        if (request) pendingRefresh = true;
        else void read(!!getSession(id).error);
      }, delay);
    };

    const flush = () => {
      frame = 0;
      const events = queue;
      queue = [];
      if (!current()) return;
      update(id, (s) => applyEvents(s, events));
      if (events.some(({ event }) => event.type === "turn_result" || event.type === "exited")) refresh();
    };
    const flushPending = () => {
      if (frame) cancelAnimationFrame(frame);
      if (queue.length) flush();
      frame = 0;
    };

    const attach = (detail?: SessionDetail) => {
      const generation = visit.generation;
      const active = () => current() && visit.generation === generation;
      const snap = detail?.snapshot;
      unsubscribe = socket.subscribe(id, {
        onEvent: (seq, event, epoch) => {
          if (!active()) return;
          queue.push({ epoch, seq, event });
          if (!frame) frame = requestAnimationFrame(flush);
        },
        onSnapshot: (snapshot) => {
          if (!active()) return;
          flushPending();
          update(id, (s) => applySnapshot(s, snapshot));
          if (!getSession(id).error) refresh(0);
        },
        onNotLive: () => {
          if (!active()) return;
          flushPending();
          const wasLive = getSession(id).live;
          update(id, setNotLive);
          if (wasLive && !getSession(id).error) refresh(0);
        },
      }, snap?.lastSeq ?? null, snap?.startedAt ?? null);
    };

    // Guard all writes, including failures and subscriptions. A transport
    // may complete an earlier request even after its AbortSignal fired.
    const read = async (full: boolean) => {
      if (!current()) return;
      request?.abort();
      const controller = new AbortController();
      request = controller;
      const active = () => current() && request === controller;
      let detail: SessionDetail | undefined;
      if (full) {
        flushPending();
        unsubscribe?.();
        unsubscribe = null;
        visit.generation++;
        clearTimeout(timer);
      }
      try {
        if (full) {
          detail = await api.get<SessionDetail>(`/api/sessions/${id}`, controller.signal);
          if (!active()) return;
          const fresh = detail;
          update(id, (s) => {
            const next = fresh.snapshot ? applySnapshot(s, fresh.snapshot) : setNotLive(s);
            return { ...next, title: fresh.summary?.title ?? next.title };
          });
        }
        const messages = `/api/sessions/${id}/messages`;
        let page = await api.get<TranscriptPage>(messages + qs({ limit: PAGE }), controller.signal);
        if (!active()) return;
        // A long running turn can fill the latest page. Read back to a known
        // persisted ID before retaining earlier pages. The number of
        // potentially missing records is bounded by the observed live tail.
        const cached = getSession(id);
        const first = page.cursor ? cached.order.indexOf(page.cursor) : -1;
        const lastSaved = cached.order.findLastIndex((key) => cached.persisted.has(key));
        if (lastSaved >= 0 && first > lastSaved && page.hasMore) {
          let remaining = first - lastSaved;
          const pages: TranscriptPage[] = [page];
          while (remaining > 0 && page.hasMore && page.cursor && !cached.persisted.has(page.cursor)) {
            const before: string = page.cursor;
            const earlier: TranscriptPage = await api.get<TranscriptPage>(messages + qs({ before, limit: Math.min(1000, Math.max(PAGE, remaining)) }), controller.signal);
            if (!active()) return;
            if (earlier.cursorReset) {
              pages.length = 0;
              pages.push(earlier);
              break;
            }
            if (!earlier.records.length || earlier.cursor === before) break;
            pages.push(earlier);
            remaining -= earlier.records.length;
            page = earlier;
          }
          const latest = pages[0]!;
          const oldest = pages[pages.length - 1]!;
          page = { ...latest, hasMore: oldest.hasMore, cursor: oldest.cursor,
            records: pages.reverse().flatMap((p) => p.records) };
        }
        update(id, (s) => mergePage(s, page, false));
      } catch (e) {
        if (active()) update(id, (s) => ({ ...s, loaded: true, error: errorMessage(e) }));
      } finally {
        if (active()) {
          request = null;
          if (full) attach(detail);
          if (pendingRefresh) {
            pendingRefresh = false;
            refresh(0);
          }
        }
      }
    };

    const visit: Visit = { lifetime, generation: 0, reload: () => read(true), refresh };
    visits.set(id, visit);
    const onChanged = (ids: string[]) => {
      if (ids.length && !ids.includes(id)) return;
      const s = getSession(id);
      if (s.error || !s.live || s.runState === "idle") refresh(0);
    };
    const onReconnect = () => {
      const s = getSession(id);
      if (s.error || (!s.live && s.loaded)) refresh(0);
    };
    socket.changedListeners.add(onChanged);
    socket.helloListeners.add(onReconnect);
    void visit.reload();
    return () => {
      lifetime.abort();
      request?.abort();
      if (visits.get(id) === visit) visits.delete(id);
      clearTimeout(timer);
      if (frame) cancelAnimationFrame(frame);
      socket.changedListeners.delete(onChanged);
      socket.helloListeners.delete(onReconnect);
      unsubscribe?.();
    };
  }, [id]);
}

export async function retryLoad(id: string) {
  await visits.get(id)?.reload();
}

/** True only when this visit advanced its cursor. A bulk load must stop otherwise. */
export async function loadOlder(id: string, signal?: AbortSignal): Promise<boolean> {
  const { hasMore, cursor } = getSession(id);
  const owner = visits.get(id);
  if (!owner || !hasMore || !cursor || signal?.aborted) return false;
  const generation = owner.generation;
  const active = () => !signal?.aborted && visits.get(id) === owner && generation === owner.generation && getSession(id).cursor === cursor && getSession(id).hasMore;
  const lifetime = owner.lifetime.signal;
  const cancel = signal && typeof AbortSignal.any === "function" ? AbortSignal.any([signal, lifetime]) : lifetime;
  try {
    const page = await api.get<TranscriptPage>(`/api/sessions/${id}/messages${qs({ before: cursor, limit: PAGE })}`, cancel);
    if (!active()) return false;
    if (page.cursorReset) {
      update(id, (s) => mergePage(s, page, false));
      await owner.reload();
      return false;
    }
    update(id, (s) => mergePage(s, page, true));
    return page.cursor !== cursor;
  } catch (error) {
    if (active()) throw error;
    return false;
  }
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
  update(id, (st) => addOptimistic(st, uuid, msg.text, msg.images, busy ? "queued" : "posting"));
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
    update(id, (st) => posted(st, uuid));
    if (!getSession(id).live) socket.resubscribe(id);
  } catch (e) {
    if (uncertainWrite(e)) {
      const failure = new Error("ExUI couldn’t confirm delivery. Check this chat and its queue before retrying.", { cause: e });
      update(id, (st) => withNotice(removeOptimistic(st, uuid), "error", failure.message));
      socket.resubscribe(id);
      visits.get(id)?.refresh();
      throw failure;
    }
    // The trust prompt explains an untrusted folder; any other failure becomes a notice.
    update(id, (st) => (isUntrustedFolder(e) ? removeOptimistic(st, uuid) : withNotice(removeOptimistic(st, uuid), "error", errorMessage(e))));
    throw e;
  }
}

export async function answer(id: string, inputId: string, response: Record<string, unknown>, thenMode?: string) {
  try {
    await api.post(`/api/sessions/${id}/answer`, { inputId, response, thenMode: thenMode ?? null });
    return true;
  } catch (e) {
    update(id, (st) => withNotice(st, "error", errorMessage(e)));
    return false;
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

export async function setEffort(id: string, effort: string | null, model?: string) {
  if (!getSession(id).live) {
    update(id, (st) => ({ ...st, model: model ?? st.model, effort }));
    return;
  }
  await control(id, "set_effort", { effort });
}

export async function cancelQueued(id: string, uuid: string) {
  await control(id, "cancel_async_message", { message_uuid: uuid });
  forgetDelivery(id, uuid);
}

export function forgetDelivery(id: string, uuid: string) {
  update(id, (s) => removeOptimistic(s, uuid));
}

export function dismiss(id: string, noticeId: number) {
  update(id, (s) => ({ ...s, notices: s.notices.filter((n) => n.id !== noticeId) }));
}
