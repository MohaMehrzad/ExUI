"use client";

import clsx from "clsx";
import { Bot, ChevronRight, ClipboardList } from "lucide-react";
import { useState } from "react";
import { Badge } from "@/components/control/kit";
import { Markdown } from "@/components/markdown";
import { EmptyState } from "@/components/ui";
import { StatusIcon, TodoList } from "@/features/chat/tool-call";
import type { PlanEntry, PlanStatus, SubagentTask, Todo } from "@/lib/session-insights";
import { useSessionUi } from "@/lib/session-ui";

function ShowInConversation({ toolId }: { toolId: string }) {
  const reveal = useSessionUi((s) => s.revealTool);
  return (
    <button type="button" className="text-[12px] text-accent hover:underline" onClick={() => reveal(toolId)}>
      Show in conversation
    </button>
  );
}

const PLAN_STATUS: Record<PlanStatus, { label: string; tone: "warn" | "ok" | "danger" | "neutral" }> = {
  awaiting: { label: "Waiting for you", tone: "warn" },
  approved: { label: "Approved", tone: "ok" },
  rejected: { label: "Sent back", tone: "danger" },
  stopped: { label: "Stopped", tone: "neutral" },
};

/** Every plan Codex proposed, newest first; approving happens on the card in the chat. */
export function PlanTab({ plans }: { plans: PlanEntry[] }) {
  if (!plans.length) {
    return (
      <EmptyState icon={<ClipboardList />} title="No plan yet">
        Switch to Plan mode (⇧Tab in the message box) and Codex proposes a plan before it changes anything.
      </EmptyState>
    );
  }
  return (
    <div className="space-y-3 p-3">
      {plans.map((p, i) => (
        <article key={p.callId} className="glass-pane rounded-well border border-edge">
          <header className="flex items-center gap-2 border-b border-edge px-3 py-2">
            <Badge tone={PLAN_STATUS[p.status].tone}>{PLAN_STATUS[p.status].label}</Badge>
            {i > 0 && <span className="text-[12px] text-fg-faint">Earlier plan</span>}
            <span className="ml-auto">
              <ShowInConversation toolId={p.callId} />
            </span>
          </header>
          <div className="max-h-[min(50dvh,36rem)] overflow-y-auto px-3.5 py-3">
            <Markdown text={p.plan} />
          </div>
          {p.feedback && <p className="border-t border-edge px-3.5 py-2 text-[12.5px] text-fg-muted">You said: {p.feedback}</p>}
          {p.planFilePath && (
            <p className="truncate border-t border-edge px-3.5 py-2 font-mono text-[11.5px] text-fg-faint" title={p.planFilePath}>
              {p.planFilePath}
            </p>
          )}
        </article>
      ))}
    </div>
  );
}

/** Subagents Codex started, with how far each got. */
export function TasksTab({ tasks }: { tasks: SubagentTask[] }) {
  const [open, setOpen] = useState<Record<string, boolean>>({});
  if (!tasks.length) {
    return (
      <EmptyState icon={<Bot />} title="No subagents yet">
        When Codex hands part of the work to a subagent, it shows up here with its progress.
      </EmptyState>
    );
  }
  return (
    <ul className="glass-pane m-3 overflow-hidden rounded-well border border-edge">
      {tasks.map((t) => {
        const expanded = open[t.callId] ?? false;
        return (
          <li key={t.callId} className="border-b border-edge last:border-0">
            <button
              type="button"
              aria-expanded={expanded}
              onClick={() => setOpen((o) => ({ ...o, [t.callId]: !expanded }))}
              className="flex w-full items-center gap-2 px-3 py-2 text-left text-[13px] transition-colors hover:bg-hover pointer-coarse:py-3"
            >
              <ChevronRight className={clsx("size-3.5 shrink-0 text-fg-faint transition-transform", expanded && "rotate-90")} aria-hidden />
              <span className="min-w-0 flex-1 truncate font-medium">{t.description}</span>
              <Badge>{t.agentType}</Badge>
              {t.steps > 0 && <span className="shrink-0 text-[11.5px] tabular-nums text-fg-faint">{t.steps} steps</span>}
              <StatusIcon status={t.status} />
            </button>
            {expanded && (
              <div className="space-y-2 px-3 pb-3 text-[13px]">
                <p className="whitespace-pre-wrap text-fg-muted">{t.prompt}</p>
                {t.result && (
                  <div className="well max-h-64 overflow-y-auto rounded-control border border-well-edge px-3 py-2">
                    <Markdown text={t.result} />
                  </div>
                )}
                <ShowInConversation toolId={t.callId} />
              </div>
            )}
          </li>
        );
      })}
    </ul>
  );
}

export function TodosTab({ todos, done, callId }: { todos: Todo[]; done: number; callId: string }) {
  return (
    <div className="p-3">
      <p className="mb-2 px-1 text-[12.5px] text-fg-muted">
        <span className="tabular-nums">
          {done} of {todos.length}
        </span>{" "}
        done
      </p>
      <div className="glass-pane rounded-well border border-edge px-3 py-2.5">
        <TodoList todos={todos} />
      </div>
      <div className="mt-2 px-1">
        <ShowInConversation toolId={callId} />
      </div>
    </div>
  );
}
