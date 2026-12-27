"use client";

import clsx from "clsx";
import {
  Bot,
  Check,
  ChevronRight,
  CircleDashed,
  CircleSlash,
  FilePen,
  FilePlus,
  FileText,
  Globe,
  ListChecks,
  MessageCircleQuestion,
  Plug,
  Search,
  SquareTerminal,
  Wrench,
  X,
} from "lucide-react";
import { memo, useState, type ReactNode } from "react";
import { CodeBlock } from "@/components/code-block";
import { Markdown } from "@/components/markdown";
import { Spinner } from "@/components/ui";
import type { Part } from "@/lib/conversation";
import { lineCount } from "@/lib/diff-stats";
import { langFromPath } from "@/lib/highlight";
import { DiffView, diffStats } from "@/features/chat/diff-view";
import type { ToolResultBlock } from "@/lib/types";

type ToolPart = Extract<Part, { kind: "tool" }>;

const str = (v: unknown): string => (typeof v === "string" ? v : v === undefined || v === null ? "" : JSON.stringify(v));

export function relPath(path: string, cwd: string | null): string {
  if (!path) return "";
  if (cwd && path.startsWith(`${cwd}/`)) return path.slice(cwd.length + 1);
  return path;
}

export function resultText(r: ToolResultBlock | null): string {
  if (!r?.content) return "";
  if (typeof r.content === "string") return r.content;
  return r.content
    .map((b) => (b.type === "text" ? (b as { text: string }).text : b.type === "image" ? "[image]" : ""))
    .filter(Boolean)
    .join("\n");
}

interface Summary {
  icon: ReactNode;
  verb: string;
  target: ReactNode;
  meta?: ReactNode;
}

function summarize(p: ToolPart, cwd: string | null): Summary {
  const i = p.input;
  const name = p.name;
  if (name === "Bash" || name === "BashOutput")
    return { icon: <SquareTerminal />, verb: "Run", target: <code className="font-mono text-[12px]">{str(i.command) || str(i.bash_id)}</code> };
  if (name === "Read") return { icon: <FileText />, verb: "Read", target: relPath(str(i.file_path), cwd) };
  if (name === "Edit" || name === "MultiEdit") {
    const edits = name === "MultiEdit" && Array.isArray(i.edits) ? (i.edits as { old_string?: string; new_string?: string }[]) : [{ old_string: str(i.old_string), new_string: str(i.new_string) }];
    let added = 0;
    let removed = 0;
    for (const e of edits) {
      const s = diffStats(e.old_string ?? "", e.new_string ?? "");
      added += s.added;
      removed += s.removed;
    }
    return {
      icon: <FilePen />,
      verb: "Edit",
      target: relPath(str(i.file_path), cwd),
      meta: (
        <span className="font-mono text-[11px]">
          <span className="text-ok">+{added}</span> <span className="text-danger">−{removed}</span>
        </span>
      ),
    };
  }
  if (name === "Write") {
    const lines = lineCount(str(i.content));
    return { icon: <FilePlus />, verb: "Write", target: relPath(str(i.file_path), cwd), meta: <span className="font-mono text-[11px] text-ok">+{lines}</span> };
  }
  if (name === "NotebookEdit") return { icon: <FilePen />, verb: "Edit notebook", target: relPath(str(i.notebook_path), cwd) };
  if (name === "Glob") return { icon: <Search />, verb: "Find", target: <code className="font-mono text-[12px]">{str(i.pattern)}</code> };
  if (name === "Grep") return { icon: <Search />, verb: "Search", target: <code className="font-mono text-[12px]">{str(i.pattern)}</code> };
  if (name === "WebFetch") {
    let host = str(i.url);
    try {
      host = new URL(host).host;
    } catch {
      /* keep raw */
    }
    return { icon: <Globe />, verb: "Fetch", target: host };
  }
  if (name === "WebSearch") return { icon: <Globe />, verb: "Search the web", target: str(i.query) };
  if (name === "Task" || name === "Agent")
    return { icon: <Bot />, verb: str(i.subagent_type) || "Agent", target: str(i.description) || str(i.prompt).slice(0, 80) };
  if (name === "TodoWrite") {
    const todos = Array.isArray(i.todos) ? (i.todos as { status?: string }[]) : [];
    const done = todos.filter((t) => t.status === "completed").length;
    return {
      icon: <ListChecks />,
      verb: "Update todos",
      target: "",
      meta: todos.length ? <span className="text-[11px] tabular-nums text-fg-faint">{`${done}/${todos.length} done`}</span> : undefined,
    };
  }
  if (name === "AskUserQuestion") {
    const q = (i.questions as { question?: string }[] | undefined)?.[0]?.question ?? "";
    return { icon: <MessageCircleQuestion />, verb: "Asked", target: q };
  }
  if (name === "ExitPlanMode") return { icon: <ListChecks />, verb: "Proposed a plan", target: "" };
  if (name.startsWith("mcp__")) {
    const [, server, ...tool] = name.split("__");
    return { icon: <Plug />, verb: `${server}`, target: tool.join("__") };
  }
  const first = Object.values(i).find((v) => typeof v === "string") as string | undefined;
  return { icon: <Wrench />, verb: name, target: first ? first.slice(0, 80) : "" };
}

export function StatusIcon({ status }: { status: ToolPart["status"] }) {
  if (status === "running") return <span className="grid size-5 place-items-center"><Spinner className="size-3.5" label="In progress" /></span>;
  if (status === "done") return <Check className="size-3.5 text-fg-faint" aria-label="Done" />;
  if (status === "error") return <X className="size-3.5 text-danger" aria-label="Failed" />;
  return <CircleSlash className="size-3.5 text-fg-faint" aria-label="Didn't finish" />;
}

export function TodoList({ todos }: { todos: { content?: string; status?: string; activeForm?: string }[] }) {
  return (
    <ul className="space-y-1 py-1">
      {todos.map((t, i) => (
        <li key={i} className="flex items-start gap-2 text-[13px]">
          {t.status === "completed" ? (
            <Check className="mt-0.5 size-3.5 shrink-0 text-ok" aria-label="Done" />
          ) : t.status === "in_progress" ? (
            <CircleDashed className="mt-0.5 size-3.5 shrink-0 animate-spin text-accent [animation-duration:3s]" aria-label="In progress" />
          ) : (
            <span className="mt-[3px] size-3 shrink-0 rounded-full border border-line-strong" aria-label="To do" />
          )}
          <span className={clsx(t.status === "completed" && "text-fg-faint line-through", t.status === "in_progress" && "font-medium")}>
            {t.status === "in_progress" ? (t.activeForm ?? t.content) : t.content}
          </span>
        </li>
      ))}
    </ul>
  );
}

function Body({ p }: { p: ToolPart }) {
  const i = p.input;
  const out = resultText(p.result);
  const output = out ? (
    <div className="mt-2">
      <pre
        className={clsx(
          "well code-text max-h-72 overflow-auto whitespace-pre-wrap break-words rounded-control border border-well-edge px-3 py-2",
          p.status === "error" ? "text-danger" : "text-fg-muted",
        )}
      >
        {out}
      </pre>
      {p.result?.truncated && <p className="mt-1 text-[11px] text-fg-faint">Output truncated.</p>}
    </div>
  ) : null;

  switch (p.name) {
    case "Bash":
      return (
        <>
          {!!str(i.description) && <p className="mb-1.5 text-[12.5px] text-fg-muted">{str(i.description)}</p>}
          <CodeBlock code={str(i.command)} lang="bash" maxHeight={200} />
          {output}
        </>
      );
    case "Edit":
      return (
        <>
          <DiffView oldText={str(i.old_string)} newText={str(i.new_string)} />
          {p.status === "error" && output}
        </>
      );
    case "MultiEdit":
      return (
        <div className="space-y-2">
          {(Array.isArray(i.edits) ? (i.edits as { old_string?: unknown; new_string?: unknown }[]) : []).map((e, k) => (
            <DiffView key={k} oldText={str(e?.old_string)} newText={str(e?.new_string)} />
          ))}
          {p.status === "error" && output}
        </div>
      );
    case "Write":
      return (
        <>
          <CodeBlock code={str(i.content)} lang={langFromPath(str(i.file_path))} maxHeight={320} />
          {p.status === "error" && output}
        </>
      );
    case "TodoWrite":
      return <TodoList todos={Array.isArray(i.todos) ? (i.todos as never[]) : []} />;
    case "ExitPlanMode":
      return (
        <div className="glass-pane rounded-control border border-edge px-4 py-3">
          <Markdown text={str(i.plan)} />
        </div>
      );
    case "Task":
    case "Agent":
      return (
        <>
          <p className="whitespace-pre-wrap text-[13px] text-fg-muted">{str(i.prompt)}</p>
          {out && (
            <div className="glass-pane mt-2 rounded-control border border-edge px-4 py-3">
              <Markdown text={out} />
            </div>
          )}
        </>
      );
    default:
      return (
        <>
          {Object.keys(i).length > 0 && <CodeBlock code={JSON.stringify(i, null, 2)} lang="json" maxHeight={240} />}
          {output}
        </>
      );
  }
}

export const ToolCall = memo(function ToolCall({ p, cwd, steps }: { p: ToolPart; cwd: string | null; steps?: number }) {
  const [open, setOpen] = useState(false);
  const s = summarize(p, cwd);
  // The latest todo list stays open; earlier ones fold to one line (open them to see that moment).
  const alwaysOpen = p.name === "TodoWrite" && !p.superseded;
  const expanded = open || alwaysOpen;
  return (
    <div className="group/tool" data-tool-id={p.id}>
      <button
        type="button"
        onClick={() => setOpen((o) => !o)}
        aria-expanded={alwaysOpen ? undefined : expanded}
        disabled={alwaysOpen}
        className="flex min-h-9 w-full items-center gap-2 rounded-control px-1 py-[max(0.125rem,var(--row-py))] text-left text-[.83rem] transition-colors hover:bg-hover pointer-coarse:min-h-11"
      >
        <span className="flex size-4 shrink-0 items-center justify-center text-fg-faint [&>svg]:size-[15px]">{s.icon}</span>
        <span className="max-w-[55%] shrink-0 truncate font-medium text-fg">{s.verb}{" "}</span>
        <span className="min-w-0 flex-1 truncate text-fg-muted">{p.inputStreaming && !s.target ? "…" : s.target}{" "}</span>
        <span className="flex shrink-0 items-center gap-2">
          {steps ? <span className="text-[11px] tabular-nums text-fg-faint">{steps} steps</span> : null}
          {s.meta}
          {!(p.name === "TodoWrite" && p.status === "done") && <StatusIcon status={p.status} />}
        </span>
        {!alwaysOpen && (
          <ChevronRight className={clsx("size-3.5 shrink-0 text-fg-faint transition-transform duration-150", expanded && "rotate-90")} aria-hidden />
        )}
      </button>
      {expanded && (
        <div className="pb-2 pl-8 pr-2 pt-1">
          <Body p={p} />
        </div>
      )}
    </div>
  );
});
