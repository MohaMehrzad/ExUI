"use client";

import clsx from "clsx";
import { Brain, ChevronRight, Copy, Check, GitBranch } from "lucide-react";
import { memo, useState } from "react";
import { Button } from "@/components/ui";
import { useStore } from "zustand";
import { createBranchEdits, useTranscriptActions, type BranchDraft } from "@/features/chat/transcript-actions";
import { errorMessage } from "@/lib/toast";
import { useCopy } from "@/components/code-block";
import { Markdown } from "@/components/markdown";
import type { Item, Part } from "@/lib/conversation";
import { ToolCall } from "@/features/chat/tool-call";
import { TeamAnswer } from "@/features/session/team-report";

const emptyEdits = createBranchEdits();

export const UserMessage = memo(function UserMessage({ item }: { item: Extract<Item, { kind: "user" }> }) {
  const [copied, copy, copyError] = useCopy();
  const { editMessage, edits = emptyEdits } = useTranscriptActions();
  const draft = useStore(edits, (map) => map.get(item.uuid));
  const setDraft = (value: BranchDraft | null) => {
    const next = new Map(edits.getState());
    if (value) next.set(item.uuid, value);
    else next.delete(item.uuid);
    edits.setState(next, true);
  };
  // Commands (/compact, …), messages with images and pending ones can't be redone from here.
  const canEdit = !!editMessage && !item.pending && !item.command && item.images.length === 0;
  if (draft && editMessage) return <EditMessage item={item} draft={draft} setDraft={setDraft} send={editMessage} />;
  return (
    <div className="group mx-auto flex w-full max-w-(--prose-col) flex-col items-end gap-1.5">
      {item.images.length > 0 && (
        <div className="flex flex-wrap justify-end gap-2">
          {item.images.map((img, i) =>
            img.source.type === "base64" ? (
              // eslint-disable-next-line @next/next/no-img-element
              <img
                key={i}
                src={`data:${img.source.media_type};base64,${img.source.data}`}
                alt={`Attached image ${i + 1}`}
                className="max-h-48 max-w-[240px] rounded-well border border-edge object-cover"
              />
            ) : null,
          )}
        </div>
      )}
      {item.text && (
        <div
          className={clsx(
            "max-w-[88%] whitespace-pre-wrap wrap-anywhere rounded-[1.35rem] rounded-br-md bg-accent-soft px-4 py-3 text-[.95rem] leading-[1.6]",
            item.pending && "opacity-60",
            item.command && "font-mono text-[13.5px]",
          )}
          dir="auto"
        >
          {item.text}
        </div>
      )}
      <div className="flex min-h-6 flex-wrap items-center gap-1 text-xs text-fg-faint opacity-0 transition-opacity group-hover:opacity-100 group-focus-within:opacity-100 pointer-coarse:opacity-100">
        {item.pending ? (
          <span>Sending…</span>
        ) : (
          <>
            {canEdit && (
              <button
                type="button"
                onClick={() => setDraft({ text: item.text, busy: false, error: null })}
                className="inline-flex min-h-6 items-center gap-1.5 rounded-full px-2 hover:bg-hover hover:text-fg pointer-coarse:min-h-10"
                aria-label="Edit and send as a new branch"
                title="Edit and send as a new branch (this conversation stays as it is)"
              >
                <GitBranch className="size-3" />
                Edit
              </button>
            )}
            <button type="button" onClick={() => copy(item.text)} className="inline-flex min-h-6 items-center gap-1.5 rounded-full px-2 hover:bg-hover hover:text-fg pointer-coarse:min-h-10" disabled={!item.text} aria-label={copied ? "Copied message" : "Copy message"}>
              {copied ? <Check className="size-3" /> : <Copy className="size-3" />}
              {copied ? "Copied" : "Copy"}
            </button>
          </>
        )}
      </div>
      {copyError && <p role="alert" className="mt-1 text-xs text-danger">{copyError}</p>}
    </div>
  );
});

/**
 * Rewrites a message as a new branch: a new session that has everything before this message, then
 * the edited text. The original conversation is left exactly as it was.
 */
function EditMessage({ item, draft, setDraft, send }: {
  item: Extract<Item, { kind: "user" }>;
  draft: BranchDraft;
  setDraft(draft: BranchDraft | null): void;
  send(uuid: string, text: string): Promise<void>;
}) {
  const { text, busy, error } = draft;
  const onDone = () => setDraft(null);
  const submit = async () => {
    if (!text.trim() || busy) return;
    setDraft({ text, busy: true, error: null });
    try {
      await send(item.uuid, text.trim());
      onDone();
    } catch (e) {
      setDraft({ text, busy: false, error: errorMessage(e) });
    }
  };
  return (
    <form
      className="mx-auto flex w-full max-w-(--prose-col) flex-col items-end gap-2"
      onSubmit={(e) => {
        e.preventDefault();
        void submit();
      }}
    >
      <textarea
        autoFocus
        value={text}
        onChange={(e) => setDraft({ ...draft, text: e.target.value })}
        onKeyDown={(e) => {
          if (e.key === "Escape") onDone();
          if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) void submit();
        }}
        rows={Math.min(10, Math.max(2, text.split("\n").length))}
        disabled={busy}
        aria-label="Edited message"
        className="glass-raised w-full max-w-[85%] resize-y rounded-pane border border-edge-strong px-4 py-2.5 text-[15px] leading-[1.6] outline-none focus:border-accent"
      />
      <p className="max-w-[85%] text-right text-[12px] text-fg-muted">This starts a new session with your edit and the messages before it. The original conversation stays here.</p>
      {error && (
        <p role="alert" className="max-w-[85%] text-right text-[12.5px] text-danger">
          {error}
        </p>
      )}
      <div className="flex gap-2">
        <Button type="button" variant="ghost" disabled={busy} onClick={onDone}>
          Cancel
        </Button>
        <Button type="submit" variant="primary" loading={busy} disabled={!text.trim()}>
          <GitBranch className="size-3.5" aria-hidden /> Send as new branch
        </Button>
      </div>
    </form>
  );
}

function Thinking({ part }: { part: Extract<Part, { kind: "thinking" }> }) {
  const [open, setOpen] = useState(false);
  const has = part.text.trim().length > 0;
  return (
    <div>
      <button
        type="button"
        onClick={() => has && setOpen((o) => !o)}
        className={clsx("flex min-h-8 items-center gap-1.5 rounded-lg py-1 text-[13px] text-fg-faint", has && "hover:text-fg-muted")}
        aria-expanded={has ? open : undefined}
      >
        <Brain className="size-3.5" aria-hidden />
        <span className={part.streaming ? "text-shimmer" : undefined}>{part.streaming ? "Thinking…" : "Thought"}</span>
        {has && <ChevronRight className={clsx("size-3 transition-transform", open && "rotate-90")} aria-hidden />}
      </button>
      {open && has && <div className="mt-1 whitespace-pre-wrap border-l-2 border-edge pl-3 text-[13px] leading-relaxed text-fg-muted">{part.text}</div>}
    </div>
  );
}

export const AssistantMessage = memo(function AssistantMessage({
  item,
  cwd,
  steps,
}: {
  item: Extract<Item, { kind: "assistant" }>;
  cwd: string | null;
  steps: Record<string, number>;
}) {
  // Consecutive tool calls are grouped into one quiet stack.
  const groups: (Part | Part[])[] = [];
  for (const p of item.parts) {
    const last = groups[groups.length - 1];
    if (p.kind === "tool" && Array.isArray(last)) last.push(p);
    else groups.push(p.kind === "tool" ? [p] : p);
  }
  return (
    <div className="flex flex-col gap-[calc(var(--stack-gap)*0.6)]">
      {groups.map((g) =>
        Array.isArray(g) ? (
          <div key={g[0]!.key} className="flex min-w-0 flex-col">
            {g.map((p) => (p.kind === "tool" ? <ToolCall key={p.key} p={p} cwd={cwd} steps={steps[p.id]} /> : null))}
          </div>
        ) : g.kind === "text" && g.team ? (
          <TeamAnswer key={g.key} run={g.team} text={g.text} original={g.original} />
        ) : g.kind === "text" ? (
          <Markdown key={g.key} text={g.text} className="prose-chat prose-transcript mx-auto w-full max-w-(--prose-col)" />
        ) : g.kind === "thinking" ? (
          <div key={g.key} className="mx-auto w-full max-w-(--prose-col)">
            <Thinking part={g} />
          </div>
        ) : null,
      )}
    </div>
  );
});

export function Divider({ label }: { label: string }) {
  return (
    <div className="flex items-center gap-3 py-1 text-xs font-medium text-fg-muted" role="separator">
      <span className="h-px flex-1 bg-edge" />
      {label}
      <span className="h-px flex-1 bg-edge" />
    </div>
  );
}

export function NoticeLine({ item }: { item: Extract<Item, { kind: "notice" }> }) {
  if (item.pre) {
    return <pre className="well code-text max-h-80 overflow-auto whitespace-pre-wrap rounded-control border border-well-edge px-3 py-2 text-fg-muted">{item.text}</pre>;
  }
  return <p className={clsx("mx-auto w-full max-w-(--prose-col) text-[13px]", item.tone === "error" ? "text-danger" : "text-fg-faint")}>{item.text}</p>;
}
