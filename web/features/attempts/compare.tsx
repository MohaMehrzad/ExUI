"use client";

import { useQuery, useQueryClient } from "@tanstack/react-query";
import clsx from "clsx";
import { Check, ChevronRight, FileDiff, GitBranch, Trash2 } from "lucide-react";
import Link from "next/link";
import { useState } from "react";
import { CodeBlock } from "@/components/code-block";
import { ConfirmDialog } from "@/components/control/kit";
import { usePageHeader } from "@/components/shell/header-slot";
import { Button, EmptyState, Spinner, StatusDot } from "@/components/ui";
import { api } from "@/lib/api";
import { basename, plural, timeAgo } from "@/lib/format";
import { useApp, useCan } from "@/lib/store";
import { errorMessage, toast } from "@/lib/toast";
import type { Attempt, AttemptDiff, AttemptGroup, LiveStatus } from "@/lib/types";

/** While attempts work, their changes are checked this often. */
const REFRESH_MS = 2500;

const STATE_LABEL: Partial<Record<LiveStatus["state"], string>> = {
  starting: "Starting",
  running: "Working",
  awaiting_input: "Needs you",
  idle: "Done",
  stopping: "Stopping",
};

/**
 * "Try N ways": the same prompt, N sessions in their own copies of the repository, side by side.
 * Keep the one you like (its changes land in your working tree, uncommitted); the rest go away.
 */
export function Compare({ id }: { id: string }) {
  const qc = useQueryClient();
  const live = useApp((s) => s.live);
  const canKeep = useCan("discard");
  const { data: group, error, isLoading, refetch } = useQuery({
    queryKey: ["attempts", id],
    queryFn: () => api.get<AttemptGroup>(`/api/attempts/${id}`),
    refetchInterval: (q) => (q.state.data?.status === "open" || q.state.data?.status === "preparing" ? REFRESH_MS : false),
  });
  const [discarding, setDiscarding] = useState(false);
  const [keeping, setKeeping] = useState<Attempt | null>(null);

  const [retrying, setRetrying] = useState(false);
  const cleanup = group?.status === "open" ? group.kept : null;
  const busy = group?.attempts.some((a) => {
    const state = live[a.sessionId]?.state;
    return state && state !== "idle" && state !== "exited";
  });

  usePageHeader(
    <div className="flex min-w-0 flex-1 items-center gap-2">
      <span className="truncate px-1 text-[14px] font-medium">{group ? `Trying ${group.attempts.length} ways` : "Attempts"}</span>
      {group && <span className="hidden truncate text-[12px] text-fg-faint sm:inline">{basename(group.repo)} · from {group.base}</span>}
      <div className="flex-1" />
      {(group?.status === "open" || group?.status === "interrupted") && canKeep && (
        <Button size="sm" variant="ghost" onClick={() => setDiscarding(true)}>
          <Trash2 className="size-3.5" aria-hidden /> {cleanup ? "Discard remaining copies" : "Discard all"}
        </Button>
      )}
    </div>,
  );

  // The group only: an open diff must not be fetched again once its copy is gone.
  const refresh = () => qc.invalidateQueries({ queryKey: ["attempts", id], exact: true });
  const keep = async (a: Attempt) => {
    try {
      await api.post(`/api/attempts/${id}/${a.n}/keep`, { revision: a.revision });
      toast.success(`Kept attempt ${a.n}`, { description: "Its changes are in your working tree, not committed." });
      await refresh();
      await qc.invalidateQueries({ queryKey: ["sessions"] });
    } catch (e) {
      setKeeping(null);
      await refresh();
      toast.error("Attempt needs attention", errorMessage(e));
    }
  };
  const retryCleanup = async () => {
    if (!cleanup || retrying) return;
    setRetrying(true);
    try {
      await api.post(`/api/attempts/${id}/${cleanup}/keep`);
      await Promise.all([refresh(), qc.invalidateQueries({ queryKey: ["sessions"] })]);
      toast.success("Cleanup complete");
    } catch (e) {
      toast.error("Cleanup incomplete", errorMessage(e));
      await refresh();
    } finally {
      setRetrying(false);
    }
  };
  const discard = async () => {
    try {
      await api.del(`/api/attempts/${id}`);
      toast.success("Discarded the attempts");
      await refresh();
    } catch (e) {
      setDiscarding(false);
      await refresh();
      toast.error("Couldn't discard", errorMessage(e));
    }
  };

  if (isLoading) {
    return (
      <div className="flex flex-1 items-center justify-center">
        <Spinner />
      </div>
    );
  }
  if (error || !group) {
    return (
      <EmptyState title="These attempts couldn't be loaded">
        {errorMessage(error)}{" "}
        <button type="button" className="text-accent hover:underline" onClick={() => void refetch()}>
          Try again
        </button>
      </EmptyState>
    );
  }

  return (
    <div className="min-h-0 flex-1 overflow-y-auto">
      <div className="mx-auto w-full max-w-[1600px] p-4 @2xl/workspace:p-6">
        <section className="mb-4 rounded-well border border-edge bg-hover/40 px-4 py-3">
          <p className="text-[12px] text-fg-faint">
            Asked {timeAgo(group.createdAt)} in {basename(group.repo)}, each in its own copy from commit {group.base}
          </p>
          <p className="mt-1 line-clamp-3 whitespace-pre-wrap text-[13.5px]">{group.prompt}</p>
        </section>
        {group.status === "preparing" || group.status === "interrupted" ? (
          <div role="status" className="mb-4 rounded-well border border-warn/30 px-4 py-3 text-[13px]">
            {group.status === "preparing" ? "Preparing the worktrees…" : (
              <>
                Setup was interrupted. Check these locations for work to save before you discard the remaining copies.
                {group.attempts.map((a) => <p key={a.n} className="mt-1 break-all font-mono">{a.worktree}</p>)}
              </>
            )}
          </div>
        ) : group.status !== "open" ? (
          <div role="status" className="mb-4 flex items-center gap-2 rounded-well border border-ok/30 bg-ok/10 px-4 py-3 text-[13px]">
            <Check className="size-4 text-ok" aria-hidden />
            {group.status === "kept"
              ? `You kept attempt ${group.kept}: its changes are in your working tree, not committed. The other copies were removed.`
              : "These attempts were discarded."}
          </div>
        ) : cleanup !== null ? (
          <div className="mb-4 flex flex-wrap items-center gap-3 rounded-well border border-warn/30 bg-warn/10 px-4 py-3 text-[13px]">
            <p role="status" className="min-w-0 flex-1 basis-56">
              {cleanup === 0
                ? "The apply result is pending. If it was interrupted, inspect your working tree before discarding the copies."
                : `Attempt ${cleanup} was applied. Cleanup is pending. Retrying removes the remaining copies and leaves your working tree unchanged.`}
            </p>
            {canKeep && cleanup > 0 && (
              <Button variant="primary" loading={retrying} disabled={busy} onClick={retryCleanup}>
                Retry cleanup
              </Button>
            )}
          </div>
        ) : (
          <p className="mb-4 text-[12.5px] text-fg-muted">
            Each attempt runs in its own copy. Review the changes below, then choose one to apply to your working tree.
          </p>
        )}
        <div
          className={clsx(
            "grid gap-4 @3xl/workspace:grid-cols-2",
            // Side by side once there's room for every attempt (four need more than three).
            group.attempts.length <= 3 ? "@5xl/workspace:grid-cols-(--cols)" : "@7xl/workspace:grid-cols-(--cols)",
          )}
          style={{ "--cols": `repeat(${group.attempts.length}, minmax(0, 1fr))` } as React.CSSProperties}
        >
          {group.status !== "preparing" && group.status !== "interrupted" && group.attempts.map((a) => (
            <AttemptCard
              key={a.n}
              groupId={id}
              attempt={a}
              status={live[a.sessionId]?.state ?? null}
              open={group.status === "open"}
              kept={group.kept === a.n}
              canKeep={canKeep && cleanup === null}
              busy={!!busy}
              onKeep={() => setKeeping(a)}
            />
          ))}
        </div>
      </div>
      <ConfirmDialog
        open={!!keeping}
        onOpenChange={(o) => !o && setKeeping(null)}
        title={keeping ? `Keep attempt ${keeping.n}?` : ""}
        description={
          keeping && (
            <>
              Its changes ({plural(keeping.files.length, "file")}, +{keeping.added} −{keeping.removed}) are applied to {basename(group.repo)} as uncommitted changes. The
              other attempts&apos; sessions stop and their copies are removed.
            </>
          )
        }
        confirmLabel="Keep this one"
        onConfirm={() => (keeping ? keep(keeping) : undefined)}
      />
      <ConfirmDialog
        open={discarding}
        onOpenChange={setDiscarding}
        title={cleanup ? "Discard remaining copies and any later edits?" : "Discard every attempt?"}
        description="Their sessions stop and their copies of the repository are removed. Your working tree isn't touched."
        confirmLabel={cleanup ? "Discard remaining copies" : "Discard all"}
        danger
        onConfirm={discard}
      />
    </div>
  );
}

function AttemptCard({
  groupId,
  attempt: a,
  status,
  open,
  kept,
  canKeep,
  busy,
  onKeep,
}: {
  groupId: string;
  attempt: Attempt;
  status: LiveStatus["state"] | null;
  open: boolean;
  kept: boolean;
  canKeep: boolean;
  busy: boolean;
  onKeep(): void;
}) {
  const [showDiff, setShowDiff] = useState(false);
  const diff = useQuery({
    queryKey: ["attempts", groupId, a.n, "diff", a.revision],
    queryFn: () => api.get<AttemptDiff>(`/api/attempts/${groupId}/${a.n}/diff`),
    enabled: open && showDiff && !!a.revision && a.files.length > 0,
    refetchInterval: (q) => q.state.data?.revision !== a.revision ? REFRESH_MS : false,
    gcTime: 0,
  });
  const matching = a.revision && diff.data?.revision === a.revision ? diff.data : null;
  const working = status === "running" || status === "starting";
  const label = status ? (STATE_LABEL[status] ?? "") : open ? "Done" : "";
  return (
    <section
      aria-labelledby={`attempt-${a.n}`}
      className={clsx("glass-raised flex min-w-0 flex-col rounded-pane border", kept ? "border-ok/50" : status === "awaiting_input" ? "border-warn/45" : "border-edge")}
    >
      <header className="flex items-center gap-2 border-b border-edge px-4 py-3">
        {status && <StatusDot state={status} />}
        <h2 id={`attempt-${a.n}`} className="min-w-0 flex-1 truncate text-[14px] font-semibold">
          Attempt {a.n} <span className="font-normal text-fg-muted">· {a.style}</span>
        </h2>
        {label && <span className={clsx("text-[12px]", status === "awaiting_input" ? "text-warn" : "text-fg-muted")}>{label}</span>}
        {kept && <span className="text-[12px] font-medium text-ok">Kept</span>}
      </header>
      <div className="flex-1 px-4 py-3">
        {open && a.previewError ? (
          <p role="alert" className="text-[13px] text-danger">{a.previewError}</p>
        ) : open && a.files.length === 0 ? (
          <p className="py-4 text-center text-[13px] text-fg-faint">{working ? "Working… changes show up here." : "No changes yet."}</p>
        ) : open ? (
          <>
            <p className="mb-2 flex items-center gap-2 text-[12.5px] text-fg-muted">
              <FileDiff className="size-3.5" aria-hidden />
              {plural(a.files.length, "file")}
              <span className="font-mono text-[11.5px]">
                <span className="text-ok">+{a.added}</span> <span className="text-danger">−{a.removed}</span>
              </span>
            </p>
            <ul className="space-y-0.5">
              {a.files.slice(0, 12).map((f) => (
                <li key={f.path} className="flex items-center gap-2 text-[12.5px]">
                  <span className="min-w-0 flex-1 truncate font-mono" title={f.path}>
                    {f.path}
                  </span>
                  <span className="shrink-0 font-mono text-[11px]">
                    <span className="text-ok">+{f.added}</span> <span className="text-danger">−{f.removed}</span>
                  </span>
                </li>
              ))}
              {a.files.length > 12 && <li className="text-[12px] text-fg-faint">and {a.files.length - 12} more</li>}
            </ul>
            <button
              type="button"
              aria-expanded={showDiff}
              onClick={() => setShowDiff((v) => !v)}
              className="mt-3 flex items-center gap-1 text-[12.5px] text-accent hover:underline"
            >
              <ChevronRight className={clsx("size-3.5 transition-transform", showDiff && "rotate-90")} aria-hidden />
              {showDiff ? "Hide the diff" : "Show the diff"}
            </button>
            {showDiff && (diff.error ? <p role="alert" className="mt-3 text-[12.5px] text-danger">{errorMessage(diff.error)}</p> : matching ? (
              <div className="mt-3"><CodeBlock code={matching.diff || "(no changes)"} lang="diff" maxHeight={420} /></div>
            ) : <Spinner className="mt-3" />)}
          </>
        ) : (
          <p className="py-2 text-[12.5px] text-fg-faint">Cleaned up.</p>
        )}
      </div>
      <footer className="flex flex-wrap items-center gap-2 border-t border-edge px-4 py-3">
        <Link href={`/s?id=${a.sessionId}`} className="inline-flex items-center gap-1.5 rounded-control px-2 py-1 text-[12.5px] text-fg-muted hover:bg-hover hover:text-fg">
          <GitBranch className="size-3.5" aria-hidden /> Open its session
        </Link>
        <div className="flex-1" />
        {open && canKeep && (
          <Button size="sm" variant="primary" onClick={onKeep} disabled={busy || !a.revision || a.files.length === 0 || (showDiff && (!matching || !!diff.error))}>
            Keep this one
          </Button>
        )}
      </footer>
    </section>
  );
}
