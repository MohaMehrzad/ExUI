"use client";

import clsx from "clsx";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { ChevronRight, Copy, Loader2, Network, X } from "lucide-react";
import { useRef, useState } from "react";
import { useCopy } from "@/components/code-block";
import { Markdown } from "@/components/markdown";
import { Button, Dialog, IconButton } from "@/components/ui";
import { ASTRA, leadLabels, NEON } from "@/lib/agent-team";
import { teamRole } from "@/lib/team-roles";
import { TaskStatus, TeamOverview, departmentFor, duration, isReviewFinding, isReviewOnlyRun, needsAttention, type Task } from "./team-overview";
import type { TeamRating, TeamRun } from "@/lib/types";
import { useTranscriptActions } from "@/features/chat/transcript-actions";
import { api } from "@/lib/api";
import { useSessions } from "@/lib/store";
import { applyTeamRating } from "@/lib/session-reducer";
import { errorMessage } from "@/lib/toast";

function runLabel(run: TeamRun) {
  if (!run.options.workspaceOnly) return leadLabels[run.options.lead];
  if (run.executor === NEON) return "Neon XHigh";
  if (run.executor === ASTRA) return "GPT-6.3-Astra";
  return run.executor;
}

const phases: Record<TeamRun["phase"], string> = {
  planning: "Assigning work",
  delegating: "Specialists working",
  executing: "Working in the project",
  reviewing: "Reviewing the result",
  complete: "Complete",
  partial: "Partial result",
  failed: "Team failed",
  stopped: "Team stopped",
};

function phaseLabel(run: TeamRun) {
  if (run.options.directChat) {
    if (run.phase === "failed") return "Failed";
    if (run.phase === "stopped") return "Stopped";
  }
  return phases[run.phase];
}

function Feedback({ session, turn, message, agent }: { session: string; turn: string; message: string; agent: TeamRun["agents"][number] }) {
  const queryClient = useQueryClient();
  const rating = useMutation({
    mutationFn: (value: boolean) => {
      const body: TeamRating = { turnId: turn, messageId: message, taskId: agent.id, model: agent.model, helpful: agent.helpful === value ? null : value };
      return api.post<TeamRun>(`/api/sessions/${session}/team-rating`, body);
    },
    onSuccess: (updated) => {
      useSessions.getState().update(session, (s) => applyTeamRating(s, updated));
      void queryClient.invalidateQueries({ queryKey: ["agent-team"] });
    },
    retry: false,
  });
  return (
    <div className="mt-3 border-t border-edge pt-2">
      <div className="flex flex-col items-start gap-1.5 sm:flex-row sm:flex-wrap sm:items-center">
        <span className="mr-auto text-[12px] text-fg-muted">Rate for future assignments</span>
        <div className="flex flex-wrap items-center gap-1.5">
          {[true, false].map((value) => (
            <Button key={String(value)} size="sm" aria-pressed={agent.helpful === value} disabled={rating.isPending}
              variant={agent.helpful === value ? "primary" : "secondary"} onClick={() => rating.mutate(value)}>
              {value ? "Helpful" : "Missed the mark"}
            </Button>
          ))}
        </div>
      </div>
      {rating.isError && <p role="alert" className="mt-1 text-danger">{errorMessage(rating.error)}</p>}
    </div>
  );
}

function Assignment({ agent, run, visit, register }: {
  agent: Task; run: TeamRun; visit(id: string): void; register(el: HTMLDetailsElement | null): void;
}) {
  const [open, setOpen] = useState(false);
  const { teamSessionId } = useTranscriptActions();
  const template = teamRole(agent.roleId);
  const dependencies = agent.dependsOn ?? [];
  const dependents = agent.id ? run.agents.filter((a) => a.dependsOn?.includes(agent.id!)).map((a) => a.id!) : [];
  const connection = agent.model.startsWith("gpt-") ? "ChatGPT" : "Antigravity";
  const report = agent.output;
  const handoff = (title: string, refs: string[]) => refs.length > 0 && (
    <div className="flex flex-wrap items-center gap-1">
      <span className="text-fg-muted">{title}</span>
      {refs.map((id) => {
        const linked = run.agents.find((task) => task.id === id);
        return linked ? (
          <button key={id} type="button" onClick={() => visit(id)} className="min-h-8 rounded-control bg-accent-soft px-2 text-left text-accent hover:bg-hover">
            {id} · {linked.role} · {isReviewFinding(linked) ? "changes requested" : linked.state}
          </button>
        ) : <span key={id}>{id}</span>;
      })}
    </div>
  );
  return (
    <details ref={register} onToggle={(e) => setOpen(e.currentTarget.open)} className="rounded-well border border-edge px-3 py-2">
      <summary className="cursor-pointer rounded-control text-[12.5px]">
        <span className="mr-2 font-semibold capitalize">{agent.role}</span>
        <TaskStatus state={agent.state} reviewFinding={isReviewFinding(agent)} />
        <span className="ml-2 text-fg-muted">{[agent.id, agent.stage, agent.elapsedMs > 0 ? duration(agent.elapsedMs) : "", agent.used === true ? "used" : agent.used === false ? "unused" : ""].filter(Boolean).join(" · ")}</span>
        <span className="mt-1 block">{agent.model}{agent.effort && ` · ${agent.effort}`}</span>
        <span dir="auto" className="line-clamp-2 text-fg-muted">{agent.task}</span>
      </summary>
      {open && <div className="mt-2 space-y-2 border-t border-edge pt-2">
        <p dir="auto" className="font-medium">{agent.task}</p>
        <p dir="auto" className="text-fg-muted">{agent.reason}</p>
        <div className="well space-y-1 rounded-control border border-well-edge p-2 text-[12px]">
          {template && <p>{agent.roleId} · {departmentFor(agent)} · {template.title}{run.options.roleIds?.includes(template.id) && ` · ${template.subject}`}</p>}
          <p>{connection} · Supplied text only</p>
          {agent.id && <p>Effort requested · {agent.requestedEffort ?? "Auto"} · Sent · {agent.effort ?? "Unreported"} · Confirmed · {agent.effectiveEffort ?? "Unknown"}</p>}
          <p>{[agent.queueMs != null ? `Queue ${agent.queueMs ? duration(agent.queueMs) : "0s"}` : "",
            agent.attempts != null ? `${agent.attempts} ${agent.attempts === 1 ? "attempt" : "attempts"}` : "",
            agent.tokens != null ? `${agent.tokens.toLocaleString()} tokens` : ""].filter(Boolean).join(" · ")}</p>
          {handoff("Depends on", dependencies)}
          {handoff("Passes work to", dependents)}
        </div>
        {agent.evidence?.length ? <div><h4 className="font-medium">Evidence</h4><ul className="list-inside list-disc text-fg-muted">
          {agent.evidence.map((e, i) => <li key={i}>{e}</li>)}
        </ul></div> : null}
        {report && (
          <div>
            <h4 className="font-medium">{isReviewFinding(agent) ? "Review findings" : needsAttention(agent) ? "Reason" : "Report"}</h4>
            <p dir="auto" tabIndex={0} className="max-h-[42dvh] overflow-y-auto whitespace-pre-wrap py-1">{report}</p>
            {agent.digest && <p className="text-[11px] text-fg-muted">Digest · <code>{agent.digest}</code></p>}
          </div>
        )}
        {teamSessionId && run.turnId && run.messageId && run.finishedAt !== null && agent.state === "done" && (
          <Feedback session={teamSessionId} turn={run.turnId} message={run.messageId} agent={agent} />
        )}
      </div>}
    </details>
  );
}

function Details({ run, original }: { run: TeamRun; original?: string }) {
  const [copied, copy, copyError] = useCopy();
  const rows = useRef(new Map<string, HTMLDetailsElement>());
  const visit = (id: string, reset: () => void) => {
    reset();
    requestAnimationFrame(() => {
      const row = rows.current.get(id);
      if (!row) return;
      row.open = true;
      row.querySelector("summary")?.focus();
      row.scrollIntoView({ block: "nearest" });
    });
  };
  return (
    <div className="space-y-3 break-words pt-2 text-[13px] leading-relaxed [overflow-wrap:anywhere]">
      {!run.turnId && run.prompt && (
        <div>
          <p dir="auto" className="max-h-36 overflow-auto whitespace-pre-wrap">{run.prompt}</p>
          <Button size="sm" variant="ghost" className="mt-1" onClick={() => copy(run.prompt)}><Copy className="size-3.5" aria-hidden />{copied ? "Copied" : "Copy request"}</Button>
          {copyError && <p role="alert" className="text-xs text-danger">{copyError}</p>}
        </div>
      )}
      {run.plan && <details className="rounded-control border border-edge px-3 py-2">
        <summary className="cursor-pointer font-medium">Team plan</summary>
        <p dir="auto" className="mt-2 whitespace-pre-wrap">{run.plan}</p>
      </details>}
      <TeamOverview run={run} visit={visit}>{(tasks, reset) => tasks.map((agent) => (
        <Assignment key={agent.id ?? agent.model} run={run} agent={agent} visit={(id) => visit(id, reset)}
          register={(element) => {
            if (!agent.id) return;
            if (element) rows.current.set(agent.id, element);
            else rows.current.delete(agent.id);
          }} />
      ))}</TeamOverview>
      {original && run.answer && (
        <details className="rounded-control border border-edge px-3 py-2">
          <summary className="cursor-pointer font-medium">Original workspace answer</summary>
          <Markdown text={original} className="prose-chat prose-transcript mt-2" />
        </details>
      )}
    </div>
  );
}

function ReportDialog({ run, original, close }: { run: TeamRun; original?: string; close(): void }) {
  const completed = run.agents.filter((a) => a.state === "done").length;
  const findings = run.agents.filter(isReviewFinding).length;
  const progress = run.agents.length === 0 ? "No specialists assigned"
    : completed === run.agents.length ? `${completed} ${completed === 1 ? "report" : "reports"} completed`
    : findings > 0 && completed + findings === run.agents.length ? `${completed} done · ${findings} requested changes`
    : `${completed} of ${run.agents.length} completed`;
  return (
    <Dialog open onOpenChange={(open) => { if (!open) close(); }} className="sm:max-w-3xl"
      title={`${runLabel(run)} · ${phaseLabel(run)}`}
      description={`${progress}${run.finishedAt ? " · " + duration(Math.max(0, run.finishedAt - run.startedAt)) + " total" : ""}`}>
      <Details run={run} original={original} />
    </Dialog>
  );
}

export function TeamProgress({ run }: { run: TeamRun }) {
  const [open, setOpen] = useState(false);
  const [dismissed, setDismissed] = useState<number | null>(null);
  const done = run.finishedAt !== null;
  if (!open && done && (run.messageId || dismissed === run.startedAt)) return null;
  return (
    <div className="mx-auto mb-1.5 w-full max-w-(--prose-col) px-3 @2xl/workspace:px-4">
      <div className={clsx("flex items-center gap-1 rounded-control px-2", done ? "bg-warn-soft text-warn" : "bg-working-soft text-working")}>
        <button type="button" aria-label={`${runLabel(run)} · ${phaseLabel(run)} · View ${run.options.directChat ? "model" : "team"} details`} className="flex min-h-9 min-w-0 flex-1 items-center gap-2 rounded-control px-1 text-left text-[12.5px]" onClick={() => setOpen(true)}>
          {done ? <Network className="size-3.5 shrink-0" aria-hidden /> : <Loader2 className="size-3.5 shrink-0 animate-spin" aria-hidden />}
          <span role="status" className="min-w-0 flex-1 truncate">{runLabel(run)} · {phaseLabel(run)}</span>
          {!!run.agents.length && <span className="shrink-0 tabular-nums">{run.agents.filter((a) => a.state === "running").length} active · {run.agents.filter((a) => a.state === "done").length}/{run.agents.length}</span>}
          <ChevronRight className="size-3.5 shrink-0" aria-hidden />
        </button>
        {done && <IconButton label="Dismiss team status" size="sm" onClick={() => setDismissed(run.startedAt)}><X className="size-3.5" /></IconButton>}
      </div>
      {open && <ReportDialog run={run} close={() => setOpen(false)} />}
    </div>
  );
}

export function TeamAnswer({ run, text, original }: { run: TeamRun; text: string; original?: string }) {
  const [open, setOpen] = useState(false);
  const lead = runLabel(run);
  if (run.options.directChat) {
    return (
      <div className="mx-auto w-full max-w-(--prose-col)">
        <p className="mb-2 text-[12.5px] text-fg-muted">{lead}{run.options.workspace?.effort && ` · ${run.options.workspace.effort}`}</p>
        {run.warnings.map((warning, i) => <p key={i} className="mb-2 break-words text-[12.5px] text-warn">{warning}</p>)}
        <Markdown text={text} className="prose-chat prose-transcript" />
      </div>
    );
  }
  const reviewed = run.agents.some((a) => a.used !== null);
  const count = run.agents.filter((a) => a.state === "done").length;
  const findings = run.agents.filter(isReviewFinding).length;
  const onlyFindings = isReviewOnlyRun(run);
  const summaryCount = run.bypass ? "Direct"
    : findings > 0 && count + findings === run.agents.length ? `${count} done · ${findings} requested changes`
    : `${count} of ${run.agents.length} done`;
  return (
    <div className="mx-auto w-full max-w-(--prose-col)">
      <button type="button" aria-label={`Team report, ${lead}`} onClick={() => setOpen(true)}
        className="mb-2 flex min-h-7 max-w-full flex-wrap items-center gap-1.5 rounded-control text-left text-[12.5px] text-fg-muted hover:text-fg">
        <Network className="size-3.5 text-accent" aria-hidden />
        <span className="font-medium text-fg">{reviewed ? run.answer ? `${lead} · Final answer` : `Reviewed by ${lead}` : "Workspace answer"}</span>
        <span>· {summaryCount}</span>
        {run.phase !== "complete" && (
          run.phase === "partial" && onlyFindings
            ? <span className="text-accent">· Review findings</span>
            : <span className="text-warn">· {phases[run.phase]}</span>
        )}
        <ChevronRight className="size-3.5" aria-hidden />
      </button>
      {!!run.warnings.length && <p className={clsx("mb-2 break-words text-[12.5px]", onlyFindings ? "text-fg-muted" : "text-warn")}>{run.warnings[0]}</p>}
      <Markdown text={text} className="prose-chat prose-transcript" />
      {open && <ReportDialog run={run} original={original} close={() => setOpen(false)} />}
    </div>
  );
}
