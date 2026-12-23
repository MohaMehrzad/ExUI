"use client";

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Trash2 } from "lucide-react";
import { useRouter } from "next/navigation";
import { useRef, useState, type RefObject } from "react";
import { Button, Dialog } from "@/components/ui";
import { api, ApiError } from "@/lib/api";
import { plural, shortPath } from "@/lib/format";
import { forgetSessions, useApp, useCan } from "@/lib/store";
import { errorMessage, toast } from "@/lib/toast";
import type { LiveStatus, PtyInfo, SessionItem } from "@/lib/types";

export function useSidebarSelection(sessions: SessionItem[] | undefined, live: Record<string, LiveStatus>) {
  const canDiscard = useCan("discard");
  const qc = useQueryClient();
  const [ids, setIds] = useState<Set<string> | null>(null);
  const selecting = canDiscard && ids !== null;
  // A hidden ExUI terminal still owns the transcript and isn't marked external.
  const { data: terminals } = useQuery({
    queryKey: ["terminals"],
    queryFn: () => api.get<PtyInfo[]>("/api/terminals"),
    enabled: selecting,
    staleTime: 0,
    refetchInterval: 15_000,
  });
  const blocked = new Map<string, string>();
  const selected = new Map<string, SessionItem>();
  if (selecting) {
    for (const term of terminals ?? []) {
      if (term.kind === "codex" && term.session_id && term.exitCode === null) blocked.set(term.session_id, "Terminal");
    }
    for (const s of sessions ?? []) {
      const state = (live[s.sessionId] ?? s.live)?.state;
      if (s.external) blocked.set(s.sessionId, "In use");
      else if (state && state !== "exited") blocked.set(s.sessionId, "Live");
      if (ids.has(s.sessionId) && !blocked.has(s.sessionId)) selected.set(s.sessionId, s);
    }
    // Never silently re-select a session that disappeared or became live during a refresh.
    if (selected.size !== ids.size) setIds(new Set(selected.keys()));
  } else if (ids) {
    setIds(null);
  }

  function toggle(id: string) {
    if (!selecting || blocked.has(id)) return;
    setIds((prev) => {
      if (!prev) return null;
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }

  return {
    canDiscard, selecting, ids, selected: [...selected.values()], blocked, toggle,
    start: () => {
      setIds(new Set());
      void qc.invalidateQueries({ queryKey: ["sessions", ""] });
    },
    finish: (remaining?: Set<string>) => setIds(remaining?.size ? remaining : null),
  };
}

export function SelectionActions({ selection, selectButton }: {
  selection: ReturnType<typeof useSidebarSelection>;
  selectButton: RefObject<HTMLButtonElement | null>;
}) {
  const qc = useQueryClient();
  const router = useRouter();
  const removeButton = useRef<HTMLButtonElement>(null);
  const cancelButton = useRef<HTMLButtonElement>(null);
  const [review, setReview] = useState<SessionItem[] | null>(null);
  const [busy, setBusy] = useState(false);
  const { selected, ids, finish } = selection;
  const changed = review?.some((s) => !ids?.has(s.sessionId));

  function closeReview() {
    setReview(null);
    requestAnimationFrame(() => (removeButton.current?.disabled ? cancelButton : removeButton).current?.focus());
  }

  async function moveToTrash() {
    if (!review?.length || busy || changed) return;
    setBusy(true);
    const moved = new Set<string>();
    let failure = "";
    // Only submit the reviewed IDs, once each. The server checks for new writers at deletion.
    for (const s of review) {
      const { live, me } = useApp.getState();
      if (!me?.can.includes("discard")) {
        failure = "This device can no longer delete sessions.";
        break;
      }
      if (live[s.sessionId]) {
        failure ||= "A selected session is now live.";
        continue;
      }
      try {
        await api.del(`/api/sessions/${encodeURIComponent(s.sessionId)}`);
        moved.add(s.sessionId);
        qc.removeQueries({ queryKey: ["session", s.sessionId] });
      } catch (error) {
        failure ||= errorMessage(error);
        if (error instanceof ApiError && [0, 401, 403, 429].includes(error.status)) break;
      }
    }
    if (moved.size) {
      forgetSessions(moved);
      qc.setQueriesData<SessionItem[]>({ queryKey: ["sessions"] }, (list) => list?.filter((s) => !moved.has(s.sessionId)));
    }
    // A lost response can follow a successful move. Refresh before offering another attempt.
    void qc.invalidateQueries({ queryKey: ["workspaces"] });
    await qc.invalidateQueries({ queryKey: ["sessions"] });
    const remaining = new Set(review.map((s) => s.sessionId).filter((id) => !moved.has(id)));
    if (remaining.size) {
      toast.error(`${moved.size} moved to Trash, ${remaining.size} unconfirmed`, failure);
    } else {
      toast.success(`${plural(moved.size, "session")} moved to Trash`);
    }
    setBusy(false);
    closeReview();
    finish(remaining);
    const current = new URL(location.href);
    if (current.pathname === "/s" && moved.has(current.searchParams.get("id") ?? "")) router.replace("/");
    else if (!remaining.size) requestAnimationFrame(() => selectButton.current?.focus());
  }

  return (
    <>
      <span role="status" className="min-w-0 flex-1 pl-1 text-[13px] font-medium tabular-nums">{selected.length} selected</span>
      <Button
        ref={cancelButton}
        size="sm"
        variant="ghost"
        className="min-h-8 pointer-coarse:min-h-11"
        autoFocus
        onClick={() => {
          finish();
          requestAnimationFrame(() => selectButton.current?.focus());
        }}
      >
        Cancel
      </Button>
      <Button
        ref={removeButton}
        size="sm"
        variant="danger"
        className="min-h-8 pointer-coarse:min-h-11"
        disabled={!selected.length || busy}
        onClick={() => setReview(selected)}
      >
        <Trash2 className="size-3.5" aria-hidden /> Delete
      </Button>
      <Dialog
        open={!!review}
        onOpenChange={(open) => { if (!open && !busy) closeReview(); }}
        hideClose
        title={`Delete ${plural(review?.length ?? 0, "session")}?`}
        description="The transcripts will move to Trash on your Mac. ExUI will remove their checkpoints. Project files stay in place."
      >
        <ul className="max-h-[40dvh] divide-y divide-line overflow-y-auto">
          {review?.map((s) => (
            <li key={s.sessionId} className="py-2 text-[13px] [overflow-wrap:anywhere]">
              <div>{s.title || s.sessionId}</div>
              <div className="mt-0.5 text-xs text-fg-muted">{shortPath(s.cwd) || "Unknown folder"}</div>
            </li>
          ))}
        </ul>
        {changed && !busy && <p role="alert" className="mt-2 text-[13px] text-danger">A session is no longer available. Cancel and review your selection.</p>}
        <div className="mt-4 flex justify-end gap-2">
          <Button disabled={busy} className="pointer-coarse:min-h-11" onClick={closeReview}>Cancel</Button>
          <Button variant="danger" className="pointer-coarse:min-h-11" disabled={changed} loading={busy} onClick={moveToTrash}>
            {busy ? "Moving…" : "Move to Trash"}
          </Button>
        </div>
      </Dialog>
    </>
  );
}
