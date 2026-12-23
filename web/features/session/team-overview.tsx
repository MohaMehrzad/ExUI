"use client";

import clsx from "clsx";
import { useState } from "react";
import { leadLabels } from "@/lib/agent-team";
import { departments, teamRole } from "@/lib/team-roles";
import type { TeamRun } from "@/lib/types";

export type Task = TeamRun["agents"][number];
type Receipt = NonNullable<TeamRun["receipts"]>[number];

export const duration = (ms: number) => ms < 100 ? "<0.1s" : ms >= 60000 ? `${Math.floor(ms / 60000)}m ${Math.floor(ms / 1000) % 60}s` : `${(ms / 1000).toFixed(1)}s`;

const taskStates: Record<Task["state"], [string, string]> = {
  waiting: ["Queued", "text-fg-muted bg-hover"],
  running: ["Running", "text-working bg-working-soft"],
  done: ["Done", "text-ok bg-ok-soft"],
  retrying: ["Retrying", "text-warn bg-warn-soft"],
  blocked: ["Blocked", "text-warn bg-warn-soft"],
  failed: ["Failed", "text-danger bg-danger-soft"],
  stopped: ["Stopped", "text-fg-muted bg-hover"],
};

export function TaskStatus({ state, reviewFinding }: { state: Task["state"]; reviewFinding?: boolean }) {
  const [name, tone] = reviewFinding ? ["Changes requested", "text-accent bg-accent-soft"] : taskStates[state];
  return <span className={clsx("rounded-md px-1.5 py-0.5 text-[11.5px] font-medium", tone)}>{name}</span>;
}

export const departmentFor = (task: Task) => task.department || teamRole(task.roleId)?.department || "Other";
export const isReviewFinding = (task: Task) =>
  task.state === "blocked" &&
  (task.role === "review" || task.stage === "review") &&
  !!task.evidence?.length;
export const isBlockedOrFailed = (task: Task) =>
  (task.state === "blocked" && !isReviewFinding(task)) || task.state === "failed";
export const needsAttention = (task: Task) => task.state === "blocked" || task.state === "failed";
export const isReviewOnlyRun = (run: TeamRun) => {
  const issues = run.agents.filter(needsAttention);
  return (
    issues.length > 0 &&
    issues.every(isReviewFinding) &&
    run.warnings.every((w) => w.startsWith("A reviewer requested changes"))
  );
};
const familyOf = (id: string) => id.startsWith("gpt-") ? "GPT" : id.startsWith("gemini-") ? "Gemini" : id.startsWith("claude-") ? "Claude" : "Other";
const count = (tasks: Task[], state: Task["state"]) => tasks.filter((a) => a.state === state).length;
const mix = (values: string[]) =>
  [...new Set(values)].map((v) => `${values.filter((s) => s === v).length} ${v}`).join(" · ");

function callLabel(receipt: Receipt, agent?: Task) {
  if (receipt.taskId === "plan") return "Lead planning";
  if (receipt.taskId === "synthesis") return "Lead synthesis";
  if (agent?.stage === "review" || agent?.role === "review") return "Critique";
  if (agent?.stage === "verification") return "Verification";
  if (agent?.stage === "help") return "Peer help";
  return agent?.role || "Specialist";
}

function CallTimeline({ run, visit }: { run: TeamRun; visit(id: string): void }) {
  const [open, setOpen] = useState(false);
  const calls = run.receipts;
  if (!calls?.length) return null;
  const expected = Math.max(calls.length, run.calls ?? 0);
  const lead = calls.filter(({ taskId }) => taskId === "plan" || taskId === "synthesis").length;
  const attempts = new Map<string, number>();
  const totals = (key: "tokens" | "outputBytes", label: string) => {
    const known = calls.filter((c) => c[key] != null);
    if (!known.length) return null;
    const value = known.reduce((sum, c) => sum + (c[key] ?? 0), 0);
    return <p>{label} · {value.toLocaleString()} across {known.length} of {expected} calls</p>;
  };
  return (
    <details className="rounded-control border border-edge px-3 py-2" onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary className="cursor-pointer rounded-control font-medium">
        Call timeline <span className="font-normal text-fg-muted">· Lead {lead} · Specialists {calls.length - lead}</span>
      </summary>
      {open && <>
        <div className="my-2 space-y-1 text-[12px] text-fg-muted">
          <p>“Returned” confirms delivery only. Check the assignment for its outcome. Workspace actions are separate.</p>
          {calls.length < expected && <p className="text-warn">Showing {calls.length} of {expected} recorded calls.</p>}
          {totals("tokens", "Reported tokens")}
          {totals("outputBytes", "Output bytes")}
        </div>
        <ol aria-label="Calls in dispatch order" tabIndex={0} className="max-h-[40dvh] divide-y divide-edge overflow-y-auto rounded-control text-[12px]">
          {calls.map((call, i) => {
            const { taskId, state } = call;
            const task = run.agents.find((a) => a.id === taskId);
            const number = (attempts.get(taskId) ?? 0) + 1;
            attempts.set(taskId, number);
            const label = callLabel(call, task);
            const usage = [
              call.queueMs != null && `Queue ${call.queueMs ? duration(call.queueMs) : "0s"}`,
              call.elapsedMs != null && `Elapsed ${duration(call.elapsedMs)}`,
              call.tokens != null && `${call.tokens.toLocaleString()} tokens`,
              call.outputBytes != null && `${call.outputBytes.toLocaleString()} bytes`,
            ].filter(Boolean);
            return (
              <li key={i} className="space-y-0.5 py-2 pr-1">
                <div className="flex flex-wrap items-center gap-x-2 font-medium">
                  <span className="text-fg-muted tabular-nums">#{i + 1}</span>
                  {task ? <button type="button" className="min-h-8 text-accent hover:underline" onClick={() => visit(taskId)}>
                    {taskId} · {label}
                  </button> : <span>{taskId} · {label}</span>}
                  {number > 1 && <span className="text-fg-muted">Attempt {number}</span>}
                  <span className={clsx("ml-auto capitalize", state === "reserved" ? "text-working" : state === "failed" ? "text-danger" : "text-fg-muted")}>{state}</span>
                </div>
                <p>{call.model}</p>
                <p className="text-fg-muted">Effort · {call.effort ?? "Unreported"} · Confirmed · {call.effectiveEffort ?? "Unknown"}</p>
                {!!usage.length && <p className="text-fg-muted tabular-nums">{usage.join(" · ")}</p>}
                {call.error && <p className="text-danger">{call.error}</p>}
              </li>
            );
          })}
        </ol>
      </>}
    </details>
  );
}

function Summary({ run }: { run: TeamRun }) {
  const { agents, options } = run;
  const reviewFindings = agents.filter(isReviewFinding).length;
  const blockedCount = agents.filter((a) => a.state === "blocked" && !isReviewFinding(a)).length;
  const metrics = [
    ["Active", count(agents, "running")],
    ["Queued", count(agents, "waiting")],
    ["Retrying", count(agents, "retrying")],
    ["Done", count(agents, "done")],
    ["Blocked", blockedCount],
    ["Failed", count(agents, "failed")],
  ] as const;
  const changed = run.requestedLead && run.requestedLead !== options.lead;
  const used = agents.filter((a) => a.used === true).length;
  const reported = agents.filter((a) => a.tokens != null);
  return (
    <section className="space-y-2" aria-label="Team overview">
      {changed && <p className="rounded-control bg-warn-soft px-3 py-2 text-warn" role="status">
        {leadLabels[options.lead]} took over from {leadLabels[run.requestedLead!]}.
      </p>}
      {run.bypass && <p className="rounded-control bg-hover px-3 py-2">Direct response · {run.bypass}</p>}
      <div className="grid grid-cols-2 gap-3">
        {!options.workspaceOnly && <p><span className="block text-[12px] text-fg-muted">Orchestrator</span><strong className="font-semibold">{leadLabels[options.lead]}</strong></p>}
        <p className="min-w-0 break-words"><span className="block text-[12px] text-fg-muted">Workspace executor</span><strong className="font-semibold">{run.executor || "Unspecified"}</strong>
          {options.workspace?.effort && <span className="block text-[12px] text-fg-muted">Requested · {options.workspace.effort}</span>}
        </p>
      </div>
      <dl className="well grid grid-cols-3 gap-2 rounded-well border border-well-edge px-3 py-2 sm:grid-cols-6">
        {metrics.map(([label, n]) => <div key={label}>
          <dt className="text-[12px] text-fg-muted">{label}</dt>
          <dd className={clsx("text-base font-semibold tabular-nums", !!n && (label === "Failed" ? "text-danger" : label === "Blocked" ? "text-warn" : label === "Active" ? "text-working" : label === "Done" ? "text-ok" : ""))}>{n}</dd>
        </div>)}
      </dl>
      <div className="space-y-1 text-[12px] text-fg-muted">
        {reviewFindings > 0 && <p className="text-accent">Review findings · {reviewFindings} {reviewFindings === 1 ? "reviewer requested changes" : "reviewers requested changes"}</p>}
        {!!agents.length && <p>Assignments · {mix(agents.map((a) => familyOf(a.model)))}{count(agents, "stopped") > 0 && ` · ${count(agents, "stopped")} stopped`}</p>}
        {agents.some((a) => a.effort) && <p>Effort · {mix(agents.map((a) => a.effort || "unspecified"))}</p>}
        {run.calls != null && <p>Advisor calls · {run.calls} of {options.maxCalls ?? 16}{run.inputBytes != null && ` · ${run.inputBytes.toLocaleString()} input bytes`}</p>}
        {!run.receipts?.length && !!reported.length && <p>Reported tokens · {reported.reduce((total, a) => total + (a.tokens ?? 0), 0).toLocaleString()} across {reported.length} of {agents.length} assignments</p>}
        {agents.some((a) => a.used != null) && <p>Lead credited {used} of {agents.length} assignments</p>}
        {run.memory?.length ? <p>Project memory · {run.memory.join(", ")}</p> : null}
        {!!run.sharedFiles.length && <p>Shared files · {run.sharedFiles.join(", ")}</p>}
      </div>
    </section>
  );
}

type Selection = { kind: "all" | "issues" } | { kind: "department"; name: string };

export function TeamOverview({ run, visit, children }: {
  run: TeamRun; visit(id: string, reset: () => void): void; children: (tasks: Task[], reset: () => void) => React.ReactNode;
}) {
  const [selection, setSelection] = useState<Selection>({ kind: "all" });
  const { agents } = run;
  const issues = agents.filter(needsAttention);
  const onlyFindings = isReviewOnlyRun(run);
  const names = [...new Set([...departments, ...agents.map(departmentFor)])];
  const groups = names.map((name) => ({ name, group: agents.filter((task) => departmentFor(task) === name) }));
  const idle = groups.filter(({ group }) => !group.length).map(({ name }) => name);
  const showDepartments = agents.some((a) => !!a.department || !!a.roleId);
  const tasks = selection.kind === "department" ? agents.filter((a) => departmentFor(a) === selection.name)
    : selection.kind === "issues" ? issues : agents;
  const reset = () => setSelection({ kind: "all" });

  return (
    <>
      <Summary run={run} />
      <CallTimeline run={run} visit={(id) => visit(id, reset)} />
      {(run.warnings.length > 0 || issues.length > 0) && (
        <section className={clsx("space-y-1 rounded-control px-3 py-2", onlyFindings ? "bg-accent-soft text-accent" : "bg-warn-soft text-warn")} aria-label={onlyFindings ? "Review findings" : "Needs attention"}>
          <h3 className="font-semibold">{onlyFindings ? "Review findings" : "Needs attention"}</h3>
          {run.warnings.map((w, i) => <p key={i}>{w}</p>)}
          {!!issues.length && <button type="button" className="min-h-9 text-left underline underline-offset-2"
            aria-pressed={selection.kind === "issues"} onClick={() => selection.kind === "issues" ? reset() : setSelection({ kind: "issues" })}>
            {onlyFindings ? `Inspect review findings (${issues.length})` : `Inspect blocked or failed tasks (${issues.length})`}
          </button>}
        </section>
      )}
      {agents.length > 0 && showDepartments && (
        <section aria-label="Departments">
          <h3 className="mb-1.5 font-medium">Departments</h3>
          <div className="flex flex-wrap gap-1.5">
            {groups.filter(({ group }) => group.length).map(({ name, group }) => {
              const active = count(group, "running");
              const blocked = group.filter(isBlockedOrFailed).length;
              const findings = group.filter(isReviewFinding).length;
              const done = count(group, "done");
              const queued = count(group, "waiting");
              const retrying = count(group, "retrying");
              const stopped = count(group, "stopped");
              const status = [`${group.length} total`, active && `${active} active`, blocked && `${blocked} ${blocked === 1 ? "issue" : "issues"}`,
                findings && `${findings} ${findings === 1 ? "finding" : "findings"}`,
                queued && `${queued} queued`, retrying && `${retrying} retrying`, stopped && `${stopped} stopped`, done && `${done} done`].filter(Boolean).join(" · ");
              const chosen = selection.kind === "department" && selection.name === name;
              return (
                <button key={name} type="button" aria-pressed={chosen} style={{ flexGrow: group.length }}
                  onClick={() => chosen ? reset() : setSelection({ kind: "department", name })}
                  className={clsx("flex min-h-14 min-w-0 basis-32 flex-col gap-1 rounded-control border px-2.5 py-2 text-left text-[12px] hover:bg-hover sm:basis-28", chosen ? "border-accent bg-accent-soft" : "border-edge")}>
                  <span className="font-semibold">{name}</span>
                  <span className={clsx("mb-auto text-[11.5px]", blocked ? "text-warn" : findings ? "text-accent" : active ? "text-working" : "text-fg-muted")}>{status}</span>
                  <span aria-hidden className="flex h-1 w-full overflow-hidden rounded-full bg-hover">
                    {group.map((a) => <span key={a.id ?? a.model} className={clsx("flex-1",
                      isReviewFinding(a) ? "bg-accent" : isBlockedOrFailed(a) || a.state === "retrying" ? "bg-warn" : a.state === "running" ? "bg-working" : a.state === "done" && "bg-ok")} />)}
                  </span>
                </button>
              );
            })}
          </div>
          {!!idle.length && <p className="mt-1.5 text-[12px] text-fg-muted">Idle · {idle.join(", ")}</p>}
        </section>
      )}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="font-semibold" aria-live="polite">
          {selection.kind === "department" ? selection.name : selection.kind === "issues" ? (onlyFindings ? "Review findings" : "Needs attention") : "Assignments"} · {tasks.length}
        </h3>
        {selection.kind !== "all" && <button type="button" onClick={reset} className="min-h-9 rounded-control px-2 text-accent hover:bg-hover">Show all tasks</button>}
      </div>
      {tasks.length === 0 && !run.bypass && <p className="text-fg-muted">{selection.kind !== "all" ? "No tasks match this filter." : run.phase === "planning" ? "Waiting for the plan…" : "No specialist assignments were recorded."}</p>}
      {children(tasks, reset)}
    </>
  );
}
