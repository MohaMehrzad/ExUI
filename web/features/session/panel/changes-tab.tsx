"use client";

import { useQuery, useQueryClient } from "@tanstack/react-query";
import clsx from "clsx";
import { ChevronRight, FileDiff, Undo2 } from "lucide-react";
import { useState } from "react";
import { Notice } from "@/components/control/kit";
import { Button, Dialog, EmptyState, Spinner } from "@/components/ui";
import { DiffView } from "@/features/chat/diff-view";
import { relPath } from "@/features/chat/tool-call";
import { nativeSoloModel, useSoloModel, useTeamSettings } from "@/lib/agent-team";
import { changesModel } from "@/lib/composer-model";
import { useTeamCatalog } from "@/lib/control/queries";
import { control, loadOlder, sendMessage } from "@/lib/session-controller";
import { parseRewindPreview, type ChangeSummary, type Turn } from "@/lib/session-insights";
import { useSessionUi } from "@/lib/session-ui";
import { getSession, useCan } from "@/lib/store";
import { errorMessage, toast } from "@/lib/toast";

/** Pages fetched at most by "Load all" (each page is a batch of messages). */
const MAX_PAGES = 100;

function Delta({ added, removed }: { added: number; removed: number }) {
  return (
    <span className="flex shrink-0 gap-1.5 font-mono text-[11.5px] tabular-nums">
      <span className="text-ok" aria-label={`${added} lines added`}>
        +{added}
      </span>
      <span className="text-danger" aria-label={`${removed} lines removed`}>
        −{removed}
      </span>
    </span>
  );
}

export function ChangesTab({
  sessionId,
  changes,
  turns,
  cwd,
  live,
  idle,
  hasMore,
}: {
  sessionId: string;
  changes: ChangeSummary;
  turns: Turn[];
  cwd: string | null;
  live: boolean;
  idle: boolean;
  hasMore: boolean;
}) {
  const [open, setOpen] = useState<Record<string, boolean>>({});
  const [rewinding, setRewinding] = useState(false);
  const [loading, setLoading] = useState(false);
  const reveal = useSessionUi((s) => s.revealTool);
  const turnNumber = (uuid: string | null) => turns.find((t) => t.uuid === uuid)?.number;

  const loadAll = async () => {
    setLoading(true);
    try {
      for (let i = 0; i < MAX_PAGES && getSession(sessionId).hasMore; i++) await loadOlder(sessionId);
    } catch (e) {
      toast.error("Couldn't load the rest of the conversation", errorMessage(e));
    } finally {
      setLoading(false);
    }
  };

  const history = hasMore && (
    <p className="mt-3 px-1 text-[12px] text-fg-faint">
      Based on the part of the conversation that is loaded.{" "}
      <button type="button" className="text-accent hover:underline disabled:opacity-60" onClick={loadAll} disabled={loading}>
        {loading ? "Loading…" : "Load all"}
      </button>
    </p>
  );

  return (
    <div className="p-3">
      {changes.files.length === 0 ? (
        <EmptyState icon={<FileDiff />} title="No file changes yet">
          Files Codex edits or writes in this session show up here, with what changed.
        </EmptyState>
      ) : (
        <>
          <div className="mb-2 flex items-center gap-2 px-1 text-[12.5px] text-fg-muted">
            <span>
              {changes.files.length} {changes.files.length === 1 ? "file" : "files"}
            </span>
            <Delta added={changes.added} removed={changes.removed} />
            <div className="flex-1" />
            <Button size="sm" variant="ghost" onClick={() => setRewinding(true)} disabled={!turns.length}>
              <Undo2 className="size-3.5" aria-hidden /> Rewind…
            </Button>
          </div>
          <ul className="glass-pane overflow-hidden rounded-well border border-edge">
            {changes.files.map((f) => {
              const expanded = open[f.path] ?? false;
              return (
                <li key={f.path} className="border-b border-edge last:border-0">
                  <button
                    type="button"
                    aria-expanded={expanded}
                    onClick={() => setOpen((o) => ({ ...o, [f.path]: !expanded }))}
                    className="flex w-full items-center gap-2 px-3 py-2 text-left transition-colors hover:bg-hover pointer-coarse:py-3"
                  >
                    <ChevronRight className={clsx("size-3.5 shrink-0 text-fg-faint transition-transform", expanded && "rotate-90")} aria-hidden />
                    <span className="min-w-0 flex-1 truncate font-mono text-[12.5px]" title={f.path}>
                      {relPath(f.path, cwd)}
                    </span>
                    {f.written && <span className="shrink-0 text-[11px] text-fg-faint">written</span>}
                    <Delta added={f.added} removed={f.removed} />
                  </button>
                  {expanded && (
                    <div className="space-y-3 px-3 pb-3">
                      {f.ops.map((op, i) => (
                        <div key={`${op.callId}:${i}`}>
                          <div className="mb-1 flex items-center gap-2 text-[11.5px] text-fg-faint">
                            <span className="font-medium text-fg-muted">{op.tool}</span>
                            {turnNumber(op.turn) && <span>after prompt {turnNumber(op.turn)}</span>}
                            <button type="button" className="ml-auto text-accent hover:underline" onClick={() => reveal(op.callId)}>
                              Show in conversation
                            </button>
                          </div>
                          <DiffView oldText={op.before} newText={op.after} maxHeight={280} />
                        </div>
                      ))}
                    </div>
                  )}
                </li>
              );
            })}
          </ul>
          <ShipActions sessionId={sessionId} files={changes.files.map((f) => relPath(f.path, cwd))} />
          {changes.failed > 0 && (
            <p className="mt-2 px-1 text-[12px] text-fg-muted">
              {changes.failed} {changes.failed === 1 ? "edit" : "edits"} failed and {changes.failed === 1 ? "isn't" : "aren't"} counted.
            </p>
          )}
        </>
      )}
      {history}
      <p className="mt-3 px-1 text-[12px] leading-relaxed text-fg-faint">Lists edits Codex made with its file tools. Changes made by shell commands or inside subagents aren&apos;t listed.</p>
      <RewindDialog open={rewinding} onOpenChange={setRewinding} sessionId={sessionId} turns={turns} cwd={cwd} live={live} idle={idle} />
    </div>
  );
}

/**
 * Finishing the job, by asking Codex: it reviews, commits or opens the pull request in this
 * session, through the same permission prompts as anything else (nothing runs behind your back).
 */
function ShipActions({ sessionId, files }: { sessionId: string; files: string[] }) {
  const canChat = useCan("chat");
  const canMode = useCan("session_mode");
  const { team } = useTeamSettings(sessionId);
  const solo = useSoloModel(sessionId);
  const catalog = useTeamCatalog(canChat && canMode && !team);
  const route = canMode ? changesModel(team, solo, catalog.data?.google.installed !== false) : undefined;
  const [sending, setSending] = useState<string | null>(null);
  if (!canChat) return null;
  const list = files.slice(0, 20).join(", ") + (files.length > 20 ? ` and ${files.length - 20} more` : "");
  const actions = [
    {
      id: "review",
      label: "Review",
      text: `Review the changes you made in this session (${list}) like a careful code reviewer: bugs, edge cases, missing tests. Don't change anything yet; list what you'd fix.`,
    },
    {
      id: "commit",
      label: "Commit",
      text: `Commit the changes you made in this session (${list}) with a clear commit message that explains why. Stage only those files, and show me the message before committing.`,
    },
    {
      id: "pr",
      label: "Open a pull request",
      text: `Push the changes from this session (${list}) to a new branch and open a pull request with gh, with a short description of what changed and why.`,
    },
  ];
  const ask = async (a: (typeof actions)[number]) => {
    setSending(a.id);
    try {
      const nativeModel = nativeSoloModel(solo);
      if (!team && nativeModel && getSession(sessionId).model !== nativeModel) {
        throw new Error("Select the model again before sending.");
      }
      // These shortcuts stay on the workspace, even in a cross-provider team.
      await sendMessage(sessionId, { text: a.text, images: [] }, {
        team: route,
      });
      toast.success(route ? "Asked the workspace executor" : "Asked Codex", { description: a.label });
    } catch (e) {
      toast.error("Couldn't send that", errorMessage(e));
    } finally {
      setSending(null);
    }
  };
  return (
    <div className="mt-3 flex flex-wrap items-center gap-1.5 px-1">
      <span className="mr-1 text-[12px] text-fg-faint">{route ? "Ask the executor to" : "Ask Codex to"}</span>
      {actions.map((a) => (
        <Button key={a.id} size="sm" variant="ghost" loading={sending === a.id} disabled={sending !== null} onClick={() => void ask(a)} className="border border-edge">
          {a.label}
        </Button>
      ))}
    </div>
  );
}

/** Pick a prompt, see what putting files back to before it would do, then do it. */
function RewindDialog({
  open,
  onOpenChange,
  sessionId,
  turns,
  cwd,
  live,
  idle,
}: {
  open: boolean;
  onOpenChange(open: boolean): void;
  sessionId: string;
  turns: Turn[];
  cwd: string | null;
  live: boolean;
  idle: boolean;
}) {
  const qc = useQueryClient();
  const canDiscard = useCan("discard");
  const [anchor, setAnchor] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const chosen = turns.find((t) => t.uuid === anchor) ?? null;
  const preview = useQuery({
    queryKey: ["rewind-preview", sessionId, anchor],
    queryFn: async () => parseRewindPreview(await control(sessionId, "rewind_files", { user_message_id: anchor, dry_run: true })),
    enabled: open && live && !!anchor,
    staleTime: 0,
    gcTime: 0,
    retry: false,
  });
  const p = preview.data;
  const ready = !!p?.canRewind && p.files.length > 0 && idle && canDiscard && !preview.isFetching && !preview.isError;

  const apply = async () => {
    if (!chosen || !ready || busy) return;
    setBusy(true);
    try {
      const r = parseRewindPreview(await control(sessionId, "rewind_files", { user_message_id: chosen.uuid, dry_run: false, previewToken: p.previewToken }));
      if (!r.canRewind) throw new Error(r.error ?? "Codex couldn't rewind these files.");
      toast.success("Files rewound", { description: `Back to how they were before prompt ${chosen.number}.` });
      void qc.invalidateQueries({ queryKey: ["git"] });
      onOpenChange(false);
      setAnchor(null);
    } catch (e) {
      toast.error("Couldn't rewind the files", errorMessage(e));
      void preview.refetch();
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      title="Rewind files"
      description="Puts the files Codex changed back to how they were before a prompt. The conversation stays as it is."
      className="max-w-xl"
    >
      {!live ? (
        <Notice>Rewinding works while the session is running. Send a message to resume it, then try again.</Notice>
      ) : (
        <>
          <fieldset>
            <legend className="mb-2 text-[12.5px] font-medium">Before which prompt?</legend>
            <div className="max-h-56 space-y-1 overflow-y-auto">
              {[...turns].reverse().map((t) => (
                <label
                  key={t.uuid}
                  className={clsx(
                    "flex cursor-pointer items-start gap-2.5 rounded-control border px-3 py-2 text-[13px] transition-colors",
                    anchor === t.uuid ? "border-accent bg-accent-soft" : "border-edge hover:bg-hover",
                  )}
                >
                  <input type="radio" name="rewind-anchor" className="mt-1 accent-(--accent)" checked={anchor === t.uuid} onChange={() => setAnchor(t.uuid)} />
                  <span className="w-6 shrink-0 tabular-nums text-fg-faint">{t.number}</span>
                  <span className="min-w-0 flex-1 truncate">{t.text}</span>
                </label>
              ))}
            </div>
          </fieldset>
          <div className="mt-4 min-h-16 rounded-control border border-edge px-3 py-2.5 text-[13px]" aria-live="polite">
            {!anchor ? (
              <p className="text-fg-muted">Choose a prompt to see what would change.</p>
            ) : preview.isLoading ? (
              <span className="flex items-center gap-2 text-fg-muted">
                <Spinner /> Checking…
              </span>
            ) : preview.error ? (
              <p className="text-danger">{errorMessage(preview.error)}</p>
            ) : !p?.canRewind ? (
              <p className="text-fg-muted">{p?.error ?? "Codex can't rewind to before this prompt."}</p>
            ) : p.files.length === 0 ? (
              <p className="text-fg-muted">No files changed after this prompt.</p>
            ) : (
              <>
                <p>
                  Takes out <span className="tabular-nums">{p.linesRemoved}</span> and puts back <span className="tabular-nums">{p.linesRestored}</span>{" "}
                  {p.linesRestored === 1 ? "line" : "lines"} in {p.files.length} {p.files.length === 1 ? "file" : "files"}:
                </p>
                <ul className="mt-1.5 space-y-0.5 font-mono text-[12px] text-fg-muted">
                  {p.files.map((f) => (
                    <li key={f} className="truncate" title={f}>
                      {relPath(f, cwd)}
                    </li>
                  ))}
                </ul>
              </>
            )}
          </div>
          {!canDiscard && <p className="mt-2 text-[12.5px] text-fg-muted">This device can preview a rewind, but rewinding is switched off for it.</p>}
          {canDiscard && !idle && <p className="mt-2 text-[12.5px] text-fg-muted">Wait until Codex finishes this turn.</p>}
        </>
      )}
      <div className="mt-5 flex justify-end gap-2">
        <Button variant="ghost" onClick={() => onOpenChange(false)}>
          Cancel
        </Button>
        <Button variant="danger" disabled={!ready} loading={busy} onClick={apply}>
          Rewind files
        </Button>
      </div>
    </Dialog>
  );
}
