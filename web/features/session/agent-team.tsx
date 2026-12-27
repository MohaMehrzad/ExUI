"use client";

import clsx from "clsx";
import { Check, ChevronDown, Network, RefreshCw, Settings2 } from "lucide-react";
import { useRef, useState } from "react";
import { GlassPanel } from "@/components/glass";
import { Button, Dialog, IconButton } from "@/components/ui";
import { ASTRA, isDirectSpecialist, leadLabels, switchTeamLead, teamDefaults, withWorkers } from "@/lib/agent-team";
import { effortsFor } from "@/lib/codex";
import { useModels, useTeamCatalog } from "@/lib/control/queries";
import type { ModelInfo, TeamCatalog, TeamOptions } from "@/lib/types";
import { TeamMemory } from "./team-memory";
import { TeamRoles } from "./team-roles";

interface Props {
  project: string | null;
  team: TeamOptions | null;
  selectTeam(value: TeamOptions | null): void;
  scope: "home" | "session" | "control";
  running?: boolean;
  executor?: string;
  executorStatus?: string | null;
  executorUsesAntigravity?: boolean;
}

export function TeamPicker(props: Props) {
  const { scope, team, running } = props;
  const [open, setOpen] = useState(false);
  const summary = team ? team.workers.length ? `${team.workers.length} selected` : team.roleIds?.length ? `${team.roleIds.length} roles · up to ${team.limit}` : `Auto · up to ${team.limit}` : "";
  const bar = team && scope !== "control";
  const trigger = useRef<HTMLButtonElement>(null);
  const select = (value: TeamOptions | null) => {
    // Moving the picker from the toolbar to the team summary replaces the
    // trigger, so the dialog cannot return focus to the original button.
    const host = !!team !== !!value ? trigger.current?.closest(".composer") : null;
    props.selectTeam(value);
    if (host) requestAnimationFrame(() => {
      if (document.activeElement === document.body) host.querySelector<HTMLElement>("[data-team-picker]")?.focus();
    });
  };
  return (
    <>
      {bar ? (
        <div className="mx-3 flex min-w-0 flex-wrap items-center justify-between gap-1 border-b border-edge py-1.5 text-[12px]">
          <button ref={trigger} data-team-picker type="button" aria-label={`Agent team, ${leadLabels[team.lead]} leads${running ? " next" : ""}`} onClick={() => setOpen(true)}
            className="flex min-h-8 min-w-0 items-center gap-1.5 rounded-lg px-1.5 font-semibold text-accent hover:bg-hover pointer-coarse:min-h-11">
            <Network className="size-3.5 shrink-0" aria-hidden />
            <span>{leadLabels[team.lead]} leads{running && " next"}</span>
            <ChevronDown className="size-3" aria-hidden />
          </button>
          <button type="button" className="flex min-h-8 min-w-0 flex-wrap items-center gap-1.5 rounded-lg px-1.5 text-fg-muted hover:bg-hover pointer-coarse:min-h-11" onClick={() => setOpen(true)}>
            <span className="sr-only">Manage specialists </span>
            {team.shareMentions && <span className="text-warn">@files on</span>}
            {team.shareChanges && <span className="text-warn">Changes on</span>}
            <span>{summary}</span> <Settings2 className="size-3.5" aria-hidden />
          </button>
          {(props.executor === ASTRA || team.workers.includes(ASTRA) || team.fallback) && (
            <span role="status" className="basis-full px-1.5 pb-1 text-warn">
              {props.executor === ASTRA && "Astra 6.3 stays selected until you change the executor. "}
              {team.workers.includes(ASTRA) && "Astra 6.3 is a saved specialist. "}
              {team.fallback && "Astra 6.3 can take over if Neon is unavailable."}
            </span>
          )}
          {props.executorUsesAntigravity && (
            <p className="basis-full px-1.5 text-fg-muted">Antigravity receives workspace context and any images you attach.</p>
          )}
          {props.executorStatus && <p role="status" className="basis-full px-1.5 pb-1 text-warn">{props.executorStatus}</p>}
        </div>
      ) : (
        <button ref={trigger} data-team-picker type="button" onClick={() => setOpen(true)} aria-label={team ? `Agent team, ${leadLabels[team.lead]} leads` : "Agent team"}
          title="Choose a team to work on this task"
          className={clsx("compose-chip team-chip", scope === "control" && "glass-raised border border-edge")}>
          <Network className="size-3.5" aria-hidden />
          <span className="team-label">{team ? leadLabels[team.lead] : scope === "control" ? "Agent team" : "Team"}</span> <ChevronDown className="size-3 opacity-60" aria-hidden />
        </button>
      )}
      {open && <TeamEditor {...props} selectTeam={select} close={() => setOpen(false)} />}
    </>
  );
}

const groups = ["All", "GPT", "Gemini", "Claude", "Selected"] as const;
const googleModel = (id?: string) => id?.replace(/-(low|medium|high|xhigh)$/, "");

function QuotaLine({ name, limits }: { name: string; limits: TeamCatalog["google"]["limits"] }) {
  if (!limits.length) return <p className="text-[12px] text-fg-muted">{name} quota unavailable. Check Antigravity before sending.</p>;
  const depleted = limits.some((l) => l.remaining === 0);
  return (
    <p className={clsx("text-[12px]", depleted ? "text-warn" : "text-fg-muted")}>
      {name} remaining · {limits.map((l) => `${l.name.toLowerCase().replace(/^five hour$/, "5-hour")} ${l.remaining}%`).join(" · ")}
      {depleted && " · Check your plan before sending."}
    </p>
  );
}

function TeamEditor({ project, team, selectTeam, scope, running, close }: Props & { close(): void }) {
  const [draft, setDraft] = useState(team ?? teamDefaults);
  const [manual, setManual] = useState(!!team?.workers.length);
  const [filter, setFilter] = useState("");
  const [group, setGroup] = useState<(typeof groups)[number]>("All");
  const codex = useModels(project);
  const discovery = useTeamCatalog();
  const data = discovery.data;
  const google = (data?.google.models ?? []).filter((m) => isDirectSpecialist(m.value) && !m.value.startsWith("gpt-"));
  const gemini = google.filter((m) => m.value.startsWith("gemini-"));
  const claude = google.filter((m) => m.value.startsWith("claude-"));
  const gpt = (codex.isError ? [] : codex.data?.models ?? []).filter((m) =>
    m.value.startsWith("gpt-") && isDirectSpecialist(m.value) && (!m.resolvedModel || m.resolvedModel === m.value));
  const all = [...gpt, ...google];
  const leadId = data?.[draft.lead];
  const max = data?.maxWorkers ?? 6;
  const busy = discovery.isFetching || codex.isFetching;
  const missing = draft.workers.filter((id) => !all.some((m) => m.value === id));
  const geminiExhausted = data?.google.limits.some((window) => window.remaining === 0);
  const claudeExhausted = data?.google.claudeLimits.some((window) => window.remaining === 0);
  const exhausted = (id: string) => (id.startsWith("claude-") && claudeExhausted) || (id.startsWith("gemini-") && geminiExhausted);
  const available = (lead: TeamOptions["lead"]) => lead === "astra"
    ? gpt.some((m) => m.value === data?.astra && effortsFor(m).some((level) => level.value === "xhigh"))
    : !geminiExhausted && gemini.some((m) => m.value === data?.neon);
  // On fallback the scheduler excludes both leads and other effort variants of Neon.
  const otherGPT = gpt.some((m) => m.value !== data?.astra);
  const otherGemini = !geminiExhausted && gemini.some((m) => googleModel(m.value) !== googleModel(data?.neon));
  const otherGoogle = !data?.google.error && (otherGemini || (!claudeExhausted && claude.length > 0));
  const canFallback = !manual && available("astra") && (otherGPT || otherGoogle);
  const fallback = canFallback && draft.lead === "neon" && !!draft.fallback && !available("neon");
  const depleted = manual && draft.workers.some(exhausted);
  const autoEligible = all.filter((m) => m.value !== data?.astra && !exhausted(m.value) &&
    (!data?.google.error || m.value.startsWith("gpt-")) &&
    (draft.lead !== "neon" || googleModel(m.value) !== googleModel(data?.neon)));
  const staleEfforts = manual && draft.workers.some((id) => draft.efforts?.[id] &&
    !effortsFor(gpt.find((m) => m.value === id)).some((e) => e.value === draft.efforts?.[id]));
  const limit = manual ? draft.workers.length : draft.limit;
  const minCalls = Math.max(6, limit + 2);
  const maxCalls = draft.maxCalls ?? 16;
  const googleWarning = data?.google.error || (data && !google.length ? "Antigravity has no available models." : "");
  const error = discovery.isError ? "Couldn’t reach the team catalog. Check ExUI on this Mac and refresh."
    : !busy && !available(draft.lead) && !fallback
      ? draft.fallback && !manual ? "Fallback requires Astra XHigh and another available specialist."
        : "This lead is unavailable. Choose another lead or refresh."
    : !busy && depleted ? "A selected specialist has exhausted its allowance. Remove it or wait for the reset."
    : !busy && !manual && !autoEligible.length ? "No available specialists for this lead. Choose models manually or refresh."
    : "";
  const invalid = !!error || !data || busy || (!!googleWarning && !fallback) || staleEfforts || limit > max || maxCalls < minCalls ||
    (manual && (!draft.workers.length || !!missing.length)) || (!manual && (draft.roleIds?.length ?? 0) > limit);
  const update = (patch: Partial<TeamOptions>) => setDraft((v) => ({ ...v, ...patch }));
  const choose = (lead: TeamOptions["lead"]) => {
    setDraft((current) => switchTeamLead(current, lead));
  };
  const toggle = (id: string) => setDraft((value) =>
    withWorkers(value, value.workers.includes(id) ? value.workers.filter((w) => w !== id) : [...value.workers, id]));
  const setEffort = (model: string, effort: string) => {
    const efforts = { ...draft.efforts };
    if (effort) efforts[model] = effort;
    else delete efforts[model];
    update({ efforts: Object.keys(efforts).length ? efforts : undefined });
  };
  // The executor can change in another tab while this roster is open.
  const choice = withWorkers({ ...draft, limit, workspace: team?.workspace }, manual ? draft.workers : []);
  if (manual) {
    delete choice.roleIds;
    delete choice.fallback;
  }
  const save = (value: TeamOptions | null) => { selectTeam(value); close(); };
  const query = filter.trim().toLowerCase();
  const roster = (name: string, models: ModelInfo[]) => {
    const visible = models.filter((m) => {
      if (m.value === leadId) return false;
      if (group === "Selected" && !draft.workers.includes(m.value)) return false;
      if (group !== "All" && group !== "Selected" && !m.value.startsWith(`${group.toLowerCase()}-`)) return false;
      return `${m.displayName} ${m.value}`.toLowerCase().includes(query);
    });
    if (!visible.length) return null;
    return (
      <fieldset className="pt-1.5">
        <legend className="px-1 text-[12px] font-semibold text-fg-muted">{name}</legend>
        {visible.map((m) => {
          const selected = draft.workers.includes(m.value);
          const disabled = !selected && (draft.workers.length >= max || exhausted(m.value));
          const effort = draft.efforts?.[m.value] ?? "";
          const levels = effortsFor(m);
          const unavailable = effort && !levels.some((e) => e.value === effort);
          return (
            <div key={m.value} className={clsx("flex min-h-11 flex-wrap items-center gap-x-2 rounded-control px-2 hover:bg-hover", disabled && "opacity-50", selected && "bg-accent-soft")}>
              <label className={clsx("flex min-h-11 min-w-0 flex-1 basis-40 items-center gap-2.5 py-1", !disabled && "cursor-pointer")}>
                <input type="checkbox" checked={selected} disabled={disabled} onChange={() => toggle(m.value)} className="size-4 shrink-0 accent-accent" aria-label={m.value} />
                <span className="min-w-0 break-words">
                  <span className="block text-[13px] font-medium">{m.displayName}{exhausted(m.value) && " · Quota exhausted"}</span>
                  <span className="block break-all text-[11.5px] text-fg-muted">{m.value}</span>
                </span>
              </label>
              {selected && (levels.length > 1 || unavailable) && (
                <select aria-label={`Effort for ${m.value}`} className="well my-1 min-h-9 max-w-full rounded-control border border-edge px-2 text-[12px]"
                  value={effort} onChange={(e) => setEffort(m.value, e.target.value)}>
                  {unavailable && <option disabled value={effort}>{effort} unavailable</option>}
                  {levels.map(({ value, label }) => <option key={value} value={value}>{value ? label : "Auto effort"}</option>)}
                </select>
              )}
            </div>
          );
        })}
      </fieldset>
    );
  };
  const gptRoster = manual && roster("ChatGPT · Codex", gpt);
  const geminiRoster = manual && roster("Gemini · Antigravity", gemini);
  const claudeRoster = manual && roster("Claude · Antigravity", claude);

  return (
    <Dialog open onOpenChange={(v) => { if (!v) close(); }} title="Agent team"
      className="team-setup sm:max-w-[570px]"
      description={running ? "Changes apply to your next message. Work already running or queued keeps its team."
        : scope === "session" ? "Choose a lead to plan, delegate and review the next task in this chat."
        : "Choose a team for new chats on this device. You can change it in each chat."}
      footer={
        <div className="space-y-3">
          <p className="text-[.78rem] leading-relaxed text-fg-muted">
            Codex and Antigravity may both receive your prompt, last team summary, reports and workspace reply.
            {draft.shareMentions && <strong className="text-warn"> Mentioned file contents are included.</strong>}
            {draft.shareChanges && <strong className="text-warn"> Reviewers can see change excerpts and command exit status.</strong>}
          </p>
          {manual && !busy && !error && !draft.workers.length && <p className="text-xs font-medium text-warn" role="status">Select at least one specialist or switch to Automatic.</p>}
          <div className="team-actions flex flex-wrap items-center justify-end gap-2">
            {team && <Button variant="ghost" className="mr-auto" onClick={() => save(null)}>Use solo</Button>}
            <Button variant="ghost" onClick={close}>Cancel</Button>
            <Button variant="primary" disabled={invalid} onClick={() => save(choice)}>
              {team ? "Save team" : "Use team"}
            </Button>
          </div>
        </div>
      }
    >
      <div className="space-y-4 pt-1 text-[.84rem]">
        <section>
          <h3 className="mb-2 text-sm font-semibold">Team lead</h3>
          <div className="grid grid-cols-[repeat(auto-fit,minmax(min(100%,7.6rem),1fr))] gap-2">
            {(["neon", "astra"] as const).map((lead) => (
              <button key={lead} type="button" disabled={!available(lead) && !(lead === "neon" && canFallback)} aria-pressed={draft.lead === lead} onClick={() => choose(lead)}
                className={clsx("flex min-w-0 flex-col rounded-well border p-3 text-left transition-colors disabled:opacity-60", lead === draft.lead ? "border-accent/70 bg-accent-soft" : "border-edge hover:bg-hover")}>
                <span className="flex flex-wrap items-center justify-between gap-1 text-sm font-semibold">
                  {leadLabels[lead]} {draft.lead === lead && <Check className="size-4 text-accent" aria-hidden />}
                </span>
                <span className="mt-0.5 block text-[12px] text-fg-muted">{lead === "astra" ? "ChatGPT · Extra high" : "Google · Extra high"}</span>
                {!busy && !available(lead) && <span className="text-[12px] text-warn">Unavailable</span>}
              </button>
            ))}
          </div>
          <div className="mt-1 flex items-center justify-between gap-2 text-[12px] text-fg-muted">
            <span aria-live="polite">{busy ? "Checking both catalogs…" : `${gpt.length} GPT · ${gemini.length} Gemini · ${claude.length} Claude`}</span>
            <IconButton size="sm" label="Refresh model catalogs" disabled={busy} onClick={() => { void discovery.refetch(); void codex.refetch(); }}>
              <RefreshCw className={clsx("size-3.5", busy && "animate-spin")} aria-hidden />
            </IconButton>
          </div>
          {!busy && codex.isError && <p role="status" className="mt-1 text-warn">Codex discovery failed. Refresh before choosing GPT models.</p>}
          {!busy && !!gemini.length && <QuotaLine name="Gemini" limits={data?.google.limits ?? []} />}
          {!busy && !!claude.length && <QuotaLine name="Claude" limits={data?.google.claudeLimits ?? []} />}
          {error && <p role="alert" className="mt-1 rounded-control bg-warn-soft p-2.5 text-warn">{error}</p>}
          {!busy && googleWarning && <p role="status" className="mt-1 text-warn">{googleWarning}</p>}
          {!busy && !error && fallback && <p role="status" className="mt-1 text-warn">Neon is unavailable. Astra will lead if Neon remains unavailable.{googleWarning && " Only ChatGPT specialists are available."}</p>}
        </section>
        <section className="space-y-2.5 border-t border-edge pt-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <h3 className="text-sm font-semibold">Specialists</h3>
            <div className="liquid flex max-w-full rounded-full p-1 text-[.78rem]" role="group" aria-label="Select specialists">
              <GlassPanel />
              {["Automatic", "Choose models"].map((label, index) => (
                <button key={label} type="button" aria-pressed={manual === !!index} onClick={() => setManual(!!index)}
                  className={clsx("min-h-8 rounded-full px-3 transition-colors", manual === !!index ? "bg-press font-semibold" : "text-fg-muted hover:text-fg")}>{label}</button>
              ))}
            </div>
          </div>
          {manual ? (
            <>
              <div className="flex flex-wrap items-center gap-2">
                <input type="search" aria-label="Filter specialists" placeholder="Find a model" value={filter} onChange={(e) => setFilter(e.target.value)}
                  className="well min-h-10 min-w-0 flex-1 basis-32 rounded-full border border-edge px-3.5 py-1.5" />
                <span aria-live="polite" className="shrink-0 text-[12px] tabular-nums text-fg-muted">{draft.workers.length} of {max} selected</span>
              </div>
              <div role="group" aria-label="Quick filters" className="flex flex-wrap gap-1">
                {groups.map((name) => (
                  <button key={name} type="button" aria-pressed={group === name} onClick={() => { setGroup(name); setFilter(""); }}
                    className={clsx("min-h-8 rounded-full border px-2.5 text-[.77rem]", group === name ? "border-accent/60 bg-accent-soft font-medium text-accent" : "border-edge text-fg-muted hover:bg-hover")}>
                    {name}
                  </button>
                ))}
              </div>
              {!busy && missing.map((id) => <button key={id} type="button" className="block break-all text-left text-warn" onClick={() => toggle(id)}>Remove unavailable model · {id}</button>)}
              <div key={group} className="max-h-[min(38dvh,20rem)] space-y-3 overflow-y-auto rounded-well border border-edge p-2" aria-label="Available specialists">
                {gptRoster}{geminiRoster}{claudeRoster}
                {!gptRoster && !geminiRoster && !claudeRoster && <p className="p-2 text-fg-muted">{busy ? "Loading…" : group === "Selected" && !draft.workers.length ? "Choose a specialist under All to see it here." : "No matching specialists."}</p>}
              </div>
              {staleEfforts && !busy && <p role="alert" className="text-warn">A saved GPT effort is unavailable. Choose a supported effort under Selected or remove the model.</p>}
              <p className="text-[12px] text-fg-muted">Only selected models get assignments. Set GPT effort on the selected row. Choosing a specialist as lead swaps it with the current lead.</p>
            </>
          ) : (
            <>
              <p className="text-[12.5px] leading-relaxed text-fg-muted">
                The lead picks specialists for each task. Astra 6.3 is reserved for lead or executor. GPT models share your Codex allowance.
              </p>
              <div className="flex flex-wrap items-center justify-between gap-2">
                <label htmlFor="exui-specialist-limit">Maximum specialists</label>
                <select id="exui-specialist-limit" className="well min-h-8 rounded-control border border-well-edge px-3 text-fg" value={draft.limit}
                  onChange={(e) => update({ limit: Number(e.target.value) })}>
                  {Array.from({ length: max }, (_, i) => i + 1).map((n) => <option key={n} value={n} disabled={n < (draft.roleIds?.length ?? 0)}>{n}</option>)}
                </select>
              </div>
              <TeamRoles selected={draft.roleIds ?? []} limit={draft.limit} apply={(ids) => update({ roleIds: ids.length ? ids : undefined })} />
              {draft.lead === "neon" && (
                <label className="flex min-h-9 cursor-pointer items-center gap-2">
                  <input type="checkbox" className="size-4 shrink-0 accent-accent" checked={!!draft.fallback} onChange={(e) => update({ fallback: e.target.checked })} />
                  Allow Astra 6.3 XHigh to lead if Neon is unavailable
                </label>
              )}
            </>
          )}
          <details className="rounded-well border border-edge px-3.5" open={maxCalls < minCalls || undefined}>
            <summary className="flex min-h-11 cursor-pointer flex-wrap items-center gap-2 py-2 font-medium">
              <span>Call limits and results</span>
              <span className={clsx("ml-auto text-[.78rem]", maxCalls < minCalls ? "text-warn" : "text-fg-muted")}>Up to {maxCalls} calls</span>
              <ChevronDown className="call-arrow size-4 shrink-0 text-fg-muted transition-transform" aria-hidden />
            </summary>
            <div className="space-y-2 pb-3">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <label htmlFor="exui-call-limit">Advisor call budget</label>
                <select id="exui-call-limit" className="well min-h-9 rounded-control border border-edge px-2" value={maxCalls}
                  onChange={(e) => update({ maxCalls: Number(e.target.value) })}>
                  {Array.from({ length: 27 }, (_, i) => i + 6).map((n) => <option key={n} disabled={n < minCalls} value={n}>{n}</option>)}
                </select>
              </div>
              {maxCalls < minCalls && <p className="text-warn" role="alert">Allow at least {minCalls} advisor calls or lower the specialist limit.</p>}
              <p className="text-[12px] text-fg-muted">Includes planning, retries, peer help and review. Workspace activity is separate.</p>
              {!!data?.performance.length && <RecentResults data={data} />}
            </div>
          </details>
        </section>
        <section className="space-y-2 border-t border-edge pt-3">
          <TeamMemory project={project} />
          <label className="flex min-h-9 cursor-pointer items-center gap-2">
            <input type="checkbox" className="size-4 accent-accent" checked={draft.shareMentions} onChange={(e) => update({ shareMentions: e.target.checked })} />
            Include text from @mentioned files
          </label>
          {draft.shareMentions && <p className="text-[12px] text-warn">Use @path/to/file.ts for up to four small project files, 16 KiB each. Leave out anything sensitive.</p>}
          <label className="flex min-h-9 cursor-pointer items-center gap-2">
            <input type="checkbox" className="size-4 shrink-0 accent-accent" checked={!!draft.shareChanges} onChange={(e) => update({ shareChanges: e.target.checked })} />
            Share change excerpts and command exit status for review
          </label>
          {draft.shareChanges && <p className="text-[12px] text-warn">Reviewers may receive code from the workspace. Check for sensitive changes{scope !== "session" && " before using this setting across new chats"}.</p>}
          <p className="text-[.78rem] leading-relaxed text-fg-muted">GPT uses Codex. Gemini and Claude use Antigravity. The executor handles project actions and approval requests.</p>
        </section>
      </div>
    </Dialog>
  );
}

function RecentResults({ data }: { data: TeamCatalog }) {
  return (
    <details className="rounded-control border border-edge px-3 py-2 text-[12px]">
      <summary className="cursor-pointer font-medium">Recent results by role</summary>
      <p className="my-2 text-fg-muted">Across the last 100 runs with specialist results, you rate usefulness and the lead marks which reports contributed.</p>
      <ul className="max-h-48 space-y-2 overflow-y-auto">
        {data.performance.map((p) => (
          <li key={`${p.model}/${p.role}/${p.effort ?? ""}`}>
            <p className="break-all font-medium">{p.model} · {p.role}{p.effort && ` · ${p.effort}`}</p>
            <p className="text-fg-muted">{p.rated > 0 && `${p.helpful}/${p.rated} helpful · `}{p.assessed > 0 && `${p.used}/${p.assessed} used · `}{p.completed} completed · {p.failed} failed{p.completed > 0 && ` · ${(p.averageMs / 1000).toFixed(1)} s avg`}</p>
          </li>
        ))}
      </ul>
    </details>
  );
}
