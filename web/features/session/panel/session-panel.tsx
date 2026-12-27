"use client";

import clsx from "clsx";
import { Tabs } from "radix-ui";
import { X } from "lucide-react";
import { useMemo, useState, type ReactNode } from "react";
import { GlassPanel } from "@/components/glass";
import { IconButton } from "@/components/ui";
import { ChangesTab, type ShipProps } from "@/features/session/panel/changes-tab";
import { ContextTab } from "@/features/session/panel/context-tab";
import { PlanTab, TasksTab, TodosTab } from "@/features/session/panel/other-tabs";
import { useStoredValue, writeStorage } from "@/lib/client-values";
import { buildBaseItems } from "@/lib/conversation";
import { deriveChanges, latestTodos, plans, subagentTasks, toolCalls, userTurns, panelTab, type PanelTabState } from "@/lib/session-insights";
import type { SessionState } from "@/lib/session-reducer";

const TAB_KEY = "exui-panel-tab";

function Count({ children, tone }: { children: ReactNode; tone?: "warn" }) {
  return (
    <span className={clsx("ml-1.5 rounded px-1 text-[11px] tabular-nums", tone === "warn" ? "bg-warn-soft text-warn" : "bg-hover text-fg-muted")}>{children}</span>
  );
}

/** What happened in the session at a glance: changes, context, plans, subagents (and todos). */
export function SessionPanel({ s, cwd, onClose, ...ship }: { s: SessionState; cwd: string | null; onClose(): void } & ShipProps) {
  const running = s.runState === "running" || s.runState === "awaiting_input" || s.runState === "starting";
  // Without the streaming draft: the panel updates per finished message, not per streamed token.
  const items = useMemo(() => buildBaseItems(s.records, s.order, running, s.pending).items, [s.records, s.order, running, s.pending]);
  const calls = useMemo(() => toolCalls(items), [items]);
  const turns = useMemo(() => userTurns(items), [items]);
  const changes = useMemo(() => deriveChanges(calls), [calls]);
  const todos = useMemo(() => latestTodos(calls), [calls]);
  const planList = useMemo(() => plans(calls, s.pending), [calls, s.pending]);
  const tasks = useMemo(() => subagentTasks(calls, s.subagentSteps), [calls, s.subagentSteps]);

  const planWaiting = planList[0]?.status === "awaiting";
  const tabs: (PanelTabState & { label: string; badge?: ReactNode })[] = [
    { id: "changes", label: "Changes", hasContent: changes.files.length > 0, badge: changes.files.length ? <Count>{changes.files.length}</Count> : null },
    { id: "context", label: "Context", hasContent: false },
    { id: "plan", label: "Plan", hasContent: planList.length > 0, urgent: planWaiting, badge: planWaiting ? <Count tone="warn">1</Count> : null },
    { id: "tasks", label: "Tasks", hasContent: tasks.length > 0, badge: tasks.length ? <Count>{tasks.length}</Count> : null },
    ...(todos ? [{ id: "todos", label: "Todos", hasContent: true, badge: <Count>{`${todos.done}/${todos.todos.length}`}</Count> }] : []),
  ];
  // Your usual tab (remembered across sessions) unless it's empty here; a click in this session wins.
  const usual = useStoredValue(TAB_KEY);
  const [shown, setShown] = useState<string | null>(null);
  const [picked, setPicked] = useState(false);
  const tab = panelTab(tabs, shown, picked, usual);
  if (tab !== shown) setShown(tab);
  const content = "min-h-0 flex-1 overflow-y-auto outline-none";

  return (
    <Tabs.Root
      value={tab}
      onValueChange={(v) => {
        setShown(v);
        setPicked(true);
        writeStorage(TAB_KEY, v);
      }}
      className="@container/details flex h-full min-h-0 flex-col"
    >
      <div className="flex min-h-0 max-h-[55%] shrink-0 items-start gap-1 overflow-y-auto px-2 py-2 short:py-1">
        <Tabs.List aria-label="Session details" className="liquid flex min-w-0 flex-1 flex-wrap items-center gap-0.5 rounded-[1.25rem] p-1">
          <GlassPanel />
          {tabs.map((t) => (
            <Tabs.Trigger
              key={t.id}
              value={t.id}
              className="flex min-h-8 min-w-0 grow items-center justify-center rounded-full px-2 text-[.79rem] @max-[20rem]/details:basis-[45%] @max-[20rem]/details:px-1 font-medium text-fg-muted outline-none transition-colors hover:text-fg focus-visible:ring-2 focus-visible:ring-accent data-[state=active]:bg-press data-[state=active]:font-semibold data-[state=active]:text-fg pointer-coarse:min-h-11"
            >
              {t.label}
              {t.badge}
            </Tabs.Trigger>
          ))}
        </Tabs.List>
        <IconButton label="Close session panel" size="sm" onClick={onClose}>
          <X className="size-4" />
        </IconButton>
      </div>
      <Tabs.Content value="changes" className={content}>
        <ChangesTab {...ship} sessionId={s.id} changes={changes} turns={turns} cwd={cwd} live={s.live} idle={!running} hasMore={s.hasMore} />
      </Tabs.Content>
      <Tabs.Content value="context" className={content}>
        <ContextTab sessionId={s.id} live={s.live} refreshKey={`${turns.length}:${running}`} />
      </Tabs.Content>
      <Tabs.Content value="plan" className={content}>
        <PlanTab plans={planList} />
      </Tabs.Content>
      <Tabs.Content value="tasks" className={content}>
        <TasksTab tasks={tasks} />
      </Tabs.Content>
      {todos && (
        <Tabs.Content value="todos" className={content}>
          <TodosTab {...todos} />
        </Tabs.Content>
      )}
    </Tabs.Root>
  );
}
