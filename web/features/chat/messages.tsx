"use client";

import clsx from "clsx";
import { Brain, ChevronRight, Copy, Check, GitBranch } from "lucide-react";
import { memo, useState } from "react";
import { Button } from "@/components/ui";
import { useTranscriptActions } from "@/features/chat/transcript-actions";
import { errorMessage } from "@/lib/toast";
import { useCopy } from "@/components/code-block";
import { Markdown } from "@/components/markdown";
import type { Item, Part } from "@/lib/conversation";
import { ToolCall } from "@/features/chat/tool-call";
import { TeamAnswer } from "@/features/session/team-report";

export const UserMessage = memo(function UserMessage({ item }: { item: Extract<Item, { kind: "user" }> }) {
  const [copied, copy] = useCopy();
  const { editMessage } = useTranscriptActions();
  const [editing, setEditing] = useState(false);
  // Commands (/compact, …), messages with images and pending ones can't be redone from here.
  const canEdit = !!editMessage && !item.pending && !item.command && item.images.length === 0;
  if (editing && editMessage) return <EditMessage item={item} onDone={() => setEditing(false)} send={editMessage} />;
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
            "glass-raised max-w-[85%] whitespace-pre-wrap break-words rounded-pane rounded-br-md border border-edge px-4 py-2.5 text-[15px] leading-[1.6]",
            item.pending && "opacity-60",
            item.command && "font-mono text-[13.5px]",
          )}
          dir="auto"
        >
          {item.text}
        </div>
      )}
      <div className="flex h-5 items-center gap-2 text-[11px] text-fg-faint opacity-0 transition-opacity group-hover:opacity-100 group-focus-within:opacity-100 pointer-coarse:opacity-100">
        {item.pending ? (
          <span>Sending…</span>
        ) : (
          <>
            {canEdit && (
              <button
                type="button"
                onClick={() => setEditing(true)}
                className="inline-flex items-center gap-1 hover:text-fg-muted"
                aria-label="Edit and send as a new branch"
                title="Edit and send as a new branch (this conversation stays as it is)"
              >
                <GitBranch className="size-3" />
                Edit
              </button>
            )}
            <button type="button" onClick={() => copy(item.text)} className="inline-flex items-center gap-1 hover:text-fg-muted" aria-label="Copy message">
              {copied ? <Check className="size-3" /> : <Copy className="size-3" />}
              {copied ? "Copied" : "Copy"}
            </button>
          </>
        )}
      </div>
    </div>
  );
});

/**
 * Rewrites a message as a new branch: a new session that has everything before this message, then
 * the edited text. The original conversation is left exactly as it was.
 */
function EditMessage({ item, onDone, send }: { item: Extract<Item, { kind: "user" }>; onDone(): void; send(uuid: string, text: string): Promise<void> }) {
  const [text, setText] = useState(item.text);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const submit = async () => {
    if (!text.trim() || busy) return;
    setBusy(true);
    setError(null);
    try {
      await send(item.uuid, text.trim());
      onDone();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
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
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Escape") onDone();
          if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) void submit();
        }}
        rows={Math.min(10, Math.max(2, text.split("\n").length))}
        aria-label="Edited message"
        className="glass-raised w-full max-w-[85%] resize-y rounded-pane border border-edge-strong px-4 py-2.5 text-[15px] leading-[1.6] outline-none focus:border-accent"
      />
      <p className="max-w-[85%] text-right text-[12px] text-fg-muted">Sends this as a new branch: a new session with everything before this message. This conversation stays as it is.</p>
      {error && (
        <p role="alert" className="max-w-[85%] text-right text-[12.5px] text-danger">
          {error}
        </p>
      )}
      <div className="flex gap-2">
        <Button type="button" variant="ghost" onClick={onDone}>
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
        className={clsx("flex items-center gap-1.5 rounded-md py-0.5 text-[13px] text-fg-faint", has && "hover:text-fg-muted")}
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
          <div key={g[0]!.key} className="-mx-2 flex flex-col">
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
