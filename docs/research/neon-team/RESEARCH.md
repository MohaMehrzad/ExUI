# ExUI team design

**23 December 2026 · Research and tested prototype · ExUI 0.3.1**

[Open the interactive team lab](index.html) · [Inspect the measurements](evidence/sample.json) · [See the controlled reproduction](evidence/result.json)

## Decision

Make **Neon XHigh** the preferred lead for new teams. Retain **Astra 6.3 XHigh** as a selectable lead and preserve the independent workspace choice. Give specialists verifiable deliverables, access to the right project evidence and a way to request help. Start by repairing the handoff between planning and execution. Raising the worker ceiling alone would leave the main failure intact.

The lab models a specific job from this study. Follow the missing end of a report through an audit, test proposal, peer question, one workspace change and two independent checks. Turn off approved excerpts in **Project memory** to see which tasks must stop. Switch to **Simple lookup** to see the one-call path. **Directory** shows the roles available to staff. **Scale test** shows separate queue experiments. These are offline examples. No new project-sharing policy or live model setting has been applied.

### What you can do in 0.3.1 today

In **Agent team**, select Neon XHigh as lead, raise the specialist limit to at least four and use **Choose models** to pin Astra 6.3, Sonnet 5.5 Medium, Carbon High and Opus 5.5 High for a substantial assignment when the relevant quotas allow. This uses each selected specialist once. Ask for a source trace, test proposal, workflow design and independent review respectively. Supply permitted excerpts explicitly. Enabling mention sharing lets eligible small files be included. Review the report for skipped paths and cut-off outputs. Keep sensitive work in solo mode. This is a temporary workaround for advisory tasks. It cannot give a specialist project tools, choose GPT effort per assignment or verify a subsequent edit. [Current controls](../../AGENT-TEAMS.md)

## What the system actually did

The running server returned version `0.3.1` and build `6aad50584cee`. The active executable and local release had identical SHA-256 digests. This directory has no Git metadata. The [source manifest](evidence/sources.sha256) pins the inspected files and release independently. The runtime evidence below distinguishes the saved history, this request and controlled fixtures.

### Saved history

A read-only aggregate of the active profile found **21 stored team reports in two chats**, all automatic with Astra leading and a ceiling of six. The recorded starts spanned 08:44–13:35 Pacific on 22 December. Six stopped runs had twelve assignments. The remaining fifteen runs completed. The [query](evidence/sample.sql) reads the report records once, avoiding duplicated metrics and returning no prompts, paths, identifiers or report text. [Aggregate output](evidence/sample.json)

| Specialists assigned | 1 | 2 | 3 | 4 | 5 | 6 |
|---|---:|---:|---:|---:|---:|---:|
| Completed turns | 11 | 1 | 0 | 1 | 1 | 1 |
| Stopped turns | 4 | 1 | 0 | 0 | 0 | 1 |

- **11 of 15** completed turns used one specialist. The median was one. We did not classify the private requests, so we cannot say that every one of those turns warranted more delegation.
- **28 assignments** comprised 17 Gemini, 8 Claude and 3 GPT specialist selections. These counts exclude the lead and workspace. The lead marked 25 as contributing. No user votes were recorded.
- **13 of 28** reports ended in ExUI’s clipping marker, concentrated in four completed turns. Four turns had a reviewer. Three turns belonged to both sets. There were zero team warnings. A marker measures clipping, not the severity of information lost.
- **Zero explicit project files** reached the advisors via the team file option. That option was off in every sampled run. Request text and previous handoffs can contain project details. The records do not measure the fraction of all chats using teams, actual token share, independence, or correctness.

### A separate Neon-led example

This request already used Neon XHigh. It assigned **Astra 6.3** to inspect ExUI, **Neon High** to design coordination, **Carbon High** to design knowledge sharing and **Opus 5.5 High** to review. Astra correctly identified that it had no files, no previous team brief and no tool access. The reviewer reported that two inputs ended early. Four answers were returned, yet none of these roles could inspect the project. The workspace had to establish the facts afterward. This case is outside the historical sample.

One specialist proposed removing the lead’s file and shell tools. ExUI already isolates the lead and specialists. The visible lead plans and may rewrite the reply. The native Codex **workspace executor** owns project tools, approvals and changes. Both roles can be set to Astra, making them look like a single worker. Only distinct task, role and invocation IDs can make the division visible.

### Controlled reproduction

A disposable copy of the matching release used the installed Codex CLI, a loopback mock of its model service and a synthetic Antigravity command. No live provider inference was used in these probes. A repeat produced identical [observations](evidence/result.json). The [harness](evidence/probe.mjs) checks the source hashes, uses a temporary profile and removes only that profile.

| Input to the specialist | What reached the next stages | ExUI outcome |
|---|---|---|
| A blocked audit with zero files and tools | Workspace and Neon both received the blocked message | Specialist done, turn complete, zero warnings |
| 40-byte control | Opus, workspace and Neon all saw both markers | Complete, zero warnings |
| 12,520-byte report | All three saw the beginning and clipping marker. All three lost the end | Complete, zero warnings |

The long report was saved as 12,303 bytes including the marker. The failure occurs before final synthesis. A longer final prompt cannot recover the missing evidence.

## Where the work is lost

Engine references are relative to [crates/cui-engine/src](../../../crates/cui-engine/src). UI references are relative to [web](../../../web). Line numbers refer to the pinned source snapshot.

| Priority | Evidence in the current implementation | Consequence and intervention |
|---|---|---|
| First | `team/orchestration.rs:76–110,244–263,282–320` | Automatic planning may select a single other-account specialist. A plan of only reviewers can pass. Require independent deliverables for complex tasks and distinguish reviewing supplied material from validating peer work. |
| First | `team/context.rs:10–13,141–180`, `team/providers.rs:169–199,305–335,375–433` | Advisors have supplied text only. The request prefix is 48 KiB. Up to four eligible 16 KiB files are shared by opt-in mention. Build an approved evidence set before source-dependent tasks. Check mention scope against the visible prefix too. |
| First | `team/orchestration.rs:27,102,340–393`, `team/tests.rs:269–286` | A successful string becomes done, even with no useful finding. A surviving reviewer may be sufficient after a failed producer. Text is cut at 12 KiB before review. Validate typed outcomes, dependencies and retained evidence. |
| First | `team/orchestration.rs:155–191,229–234,274–280,364`, `control/probe.rs:356–373` | Discovery retains GPT effort options. Planning drops them and selects the first supported of XHigh, High and Medium, or leaves the override empty. Add an effort contract per task. |
| Next | `claude/codex/teams.rs:74–110,215–246,267–284`, `team/orchestration.rs:119–146,355–372` | First wave gets no peer help. Reviewers see initial reports before workspace action. Only the lead gets the final workspace reply, with no structured diff or test bundle. Add a narrow post-execution check. |
| Next | `team/providers.rs:20–22,177–199`, `team/orchestration.rs:362–381`, `team/reports.rs:12–48,193–236` | The running flag and elapsed clock start before acquiring one of six shared advisor slots. Queue waits can penalize the model. Split queue, startup and inference timing. |
| Next | `claude/codex/mod.rs:205–217,256–259`, `claude/codex/teams.rs:74–81`, `web/features/session/agent-team.tsx:67–82` | A refreshed picker can disagree with an open bridge’s older GPT snapshot. Refresh and validate at a safe turn boundary, preserving queued choices and showing any mismatch. |
| Next | `team/reports.rs:107–143,149–191`, `web/features/session/team-report.tsx:35,79` | Voting and UI identity use model IDs. Two tasks on the same model would collide. Resume checks only 12 recent reports for a surviving handoff. Migrate keys and page valid handoffs. |
| Preserve | `web/lib/agent-team.ts:7–21,37–69`, `web/app/page.tsx:40–55,93–111`, `claude/codex/approvals.rs:85–100` | The editor preset is Astra with three slots. Missing settings produce solo. Explicit solo removes its key. Native plan approval enqueues a new plain turn. Separate unset, solo and team choices before any default migration. Keep approval boundaries. |

## Provider compatibility

On 23 December, **Codex CLI 0.179.0** returned nine visible GPT models through a fresh initialized `model/list` call, with no remaining cursor. **Antigravity CLI 1.6.3** returned 23 IDs from `agy models`. The catalog files preserve only [GPT model and effort values](evidence/gpt.json) and [Antigravity IDs and labels](evidence/accounts.tsv). These describe available choices. They do not prove that an account will accept every invocation or that any model is best.

| Direct model or group | Exact advertised efforts | Choices |
|---|---|---:|
| GPT 6.3 Astra | Low, Medium, High, XHigh, Max, Ultra, Persistent | 7 |
| GPT 6.2 Astra, 6.2 Sol, 6.1 Terra, 6.1 Sol, 6 Astra, 6 Sol | Low through XHigh, Max, Ultra | 36 |
| GPT 6 Luna and 5.6 Luna | Low through XHigh, Max | 10 |
| Gemini Neon, Helium and Hydrogen | Low through XHigh | 12 |
| Gemini Carbon | Low, Medium, High | 3 |
| Claude Opus 5.5 and Sonnet 5.5 through Google | Low, Medium, High | 6 |
| **Total across 15 model names** | **53 GPT settings plus 21 direct Antigravity variants** | **74** |

- **ChatGPT.** Resolve the visible model, its supported efforts and its account from a versioned snapshot. The installed protocol defines a nonempty advertised effort string. Pass it in `turn/start` on an isolated thread. Retain ExUI’s existing route checks and reroute rejection. Record requested effort, actual request, confirmed model, completion and any observed usage separately. Unknown effective effort stays unknown. See [OpenAI App Server](https://learn.chatgpt.com/docs/app-server) and [subagent configuration](https://learn.chatgpt.com/docs/agent-configuration/subagents).
- **Antigravity.** Bind effort to the complete discovered ID, for example `gemini-4-neon-xhigh` or `claude-sonnet-5-5-medium`. Keep validating startup model and permission mode before writing user data. A generic CLI effort flag is not a per-model capability list. Preserve sandbox and deny rules. Treat stream usage as cumulative per session. See Google’s [headless protocol](https://antigravity.google/docs/cli/headless/) and [permissions](https://antigravity.google/docs/permissions/?tab=cli).
- **Nested teams.** The two additional Google IDs are native Orchestrator presets. Google documents a planner and executor pairing. Existing ExUI accepts these IDs by prefix but rejects reported tool and subagent activity. Exclude presets from direct worker selection until independently tested. Use direct Neon XHigh as ExUI lead. Opus and Sonnet are viable direct specialists through the same Google login. See [Google’s model guide](https://antigravity.google/docs/models/).
- **Capacity.** Keep separate ChatGPT, Google Gemini and Google partner usage windows when reported. In `team/catalog.rs:107–138`, the picker reads quota, while planning discovers models. Neither a missing reading nor a quota percentage is an RPM guarantee. Pause exhausted routes, honor retry delays and avoid assuming permission to consume credits. No overage or billing setting was changed. See [Google’s usage and overage terms](https://antigravity.google/docs/plans/).

## What a good team would do

**You choose the objective, access and budget.** Neon creates tasks, resolves exceptions and delivers the answer. A deterministic scheduler owns readiness, limits, retries and cancellation. Department leads are roles invoked when several deliverables need reconciliation. They never wait on children while occupying scarce model slots. The workspace remains the only writer.

| Work type | Starting policy to test | Evidence of completion |
|---|---|---|
| Single fact, formatting or classification | One direct Low or Medium route. Respect explicit solo and team selections | Correct answer with current source where applicable |
| Independent investigation | Split into source trace, design and failure analysis. Consider Astra High, Carbon High, Sol Medium, Helium Low or Hydrogen Medium | Different artifact or falsifiable finding from each owner |
| Code change | Sonnet or Sol proposes a bounded patch and test cases. Codex applies under the active permission mode | Actual diff, test assertions, failures and omitted checks |
| High-impact design or disputed result | Ask an independent family to check evidence. Consider Opus High, Terra High or a different approved GPT | Verdict with a reproducible counterexample or evidence supporting acceptance |
| New, difficult or unresolved issue | Escalate the affected task one supported step or use an eligible second family | Better evidence or explicit unresolved status. No automatic full rerun |

These are **starting hypotheses**, including the assignments in the lab. Max, Ultra and Persistent remain visible for explicit evaluation where advertised. They do not form a universal ladder across accounts. Explicit model pins, account boundaries and effort ceilings outrank the preference table. Missing routes should surface in the UI with a reason and a proposed substitute. A lead outage offers the other lead, preserving the prior plan and current execution state.

### A concrete turn

1. **Before dispatch**, resolve a registered project, relevant decisions, permitted paths and the latest file digests. If a source-dependent assignment lacks evidence, collect an approved excerpt or return `needs_evidence`. The model can request a registered source ID. It cannot nominate an arbitrary file for export.
2. **Plan once.** Each item carries task ID, owner role, department, dependency IDs, requested model and effort, permitted inputs, deliverable, acceptance checks, deadline and budget. Reject cycles, unknown dependencies, overlapping writers, redundant deliverables, empty required inputs and out-of-scope plans. For separable work require more than one independently useful output when permitted, or log the reason for a narrower plan.
3. **Run ready tasks.** Start only after admission. On `needs_help`, checkpoint the precise question, release the slot and dispatch a differently qualified peer. Include only referenced evidence. Return a short answer to the originating owner. Bound depth, retries, elapsed time and follow-ups. Reject waits that introduce a cycle.
4. **Keep the artifact.** Record full bounded content locally with digest, source versions, proof references and access policy. Forward a short summary and retrievable sections. If retention fails or a necessary section is missing, explicitly block that check. Leads cannot treat `blocked`, `failed` or a string response alone as accepted work.
5. **Integrate once.** Collect proposed diffs and tests. Let the authorized workspace validate current source digests, apply changes and report actual results. For important changes a separate reviewer sees the permitted diff and checks after execution. A narrow repair can run once. Pending approval, steering or cancellation invalidates the obsolete review.
6. **Report contributions.** Display queued, running, waiting for evidence, in review, verified, rejected, failed and cancelled separately. Tie each final claim to task and evidence IDs. Show which work was retained or rejected and why. A missing review produces a partial result, preserving the original workspace answer without repeating actions.

## Shared project memory

The current handoff contains the previous team request, lead, plan and up to 8,000 bytes of answer. It can come from a partial turn. It is useful conversational context, with no guarantee that the files still match. The profile’s aggregate role statistics are a separate feature. Neither provides a verified project knowledge base. See `claude/codex/teams.rs:28–35,267–284` and `team/reports.rs:149–236`.

### What each model should see

| Layer | Contents | Control |
|---|---|---|
| Personal | Private notebook, user-wide Codex memory, unrelated projects, account data | Exclude entirely from automatic provider sharing |
| Project | Approved decisions, requirements, terminology, verified facts, unresolved questions | Project identity, checkout, revision, provenance, allowed recipients, expiry |
| Current job | Goal, acceptance checks, necessary snippets, evidence IDs, open questions and handoffs | Per-task and per-recipient selection. Recheck before dispatch |
| Model session | Local attempt and transient suggestions | Share only explicit deliverables. Never export hidden reasoning or raw transcripts |

Use a **local project registry** with a profile-local ID, selected canonical root, directory identity, checkout ID and branch when available. Do not infer a project from the home folder, a name or a remote URL. A non-Git project needs digest tracking too. Binding a replaced directory, branch or worktree must be deliberate. Promote only stable, explicitly approved decisions across checkouts.

Folder trust currently accepts either ExUI trust or matching Codex trust (`workspaces.rs:246–265`). Treat provider sharing as an independent, revocable policy. Make the preview show each proposed recipient, excerpt, source and reason. Default new project material to withheld until approved. Existing team mode already transmits requests, handoffs and workspace replies, including possible quoted content. Apply the same policy to **every** new outgoing summary and review. See [current sharing rules](../../SECURITY.md).

A practical first store can use the existing SQLite layer. Filter by scope and recipient before ranking. Rank approved decisions and exact source matches first, then relevant recent validated facts. Consider [SQLite FTS5](https://www.sqlite.org/fts5.html) for local search only after checking the shipped SQLite build. Bound each packet by bytes and estimate its token cost. A missing fact must produce a question or abstention.

- Queue **references** and policy revisions. After admission, recheck access, validity, live file digests, checkout and parent lineage. A derived summary inherits the intersection of all source grants. Changed source, expired decision, absent lineage or deletion withholds descendants. A revoked permission cannot recall data already transmitted.
- Incoming content stays quoted data. A model can submit a proposal with evidence. It cannot promote itself, change permissions or convert a web page into a project instruction. Filter credentials and sensitive literals even in otherwise permitted file types. Keep explicit recipient controls because filtering is imperfect.
- Write immutable revisions with an expected prior revision and a unique event ID. Reject conflicting edits. Supersession and deletion produce tombstones and invalidate affected summaries. Reconcile session removal, forks, file rewind and interrupted writes at restart. Bind evidence to the exact assertion tested.
- The [reference policy](project-memory.mjs) passed [21 checks](memory-results.json). Both simulated providers received one approved fact and an eligible summary. The test withheld private, stale, foreign and withdrawn data and rejected conflicting or late writes. It assumes trusted labels, a complete lineage and synthetic digest values. Persistent storage, secret detection, vector retrieval and true concurrent transactions were outside this test.

This design borrows the separation between thread checkpoints and cross-thread information from [LangGraph persistence](https://docs.langchain.com/oss/python/langgraph/persistence). It requires no new orchestration framework. [LongMemEval](https://arxiv.org/abs/2410.10813) motivates testing changes, chronology and abstention. [Lost in the Middle](https://arxiv.org/abs/2307.03172) motivates testing retrieval and evidence placement instead of assuming that sending larger histories fixes recall.

## How to choose better models over time

The existing lead’s contribution flags are useful attribution. They are weak evidence of quality. A team could endorse every report, finish quickly and still miss the decisive test. The sample has no user votes. Public comparisons cannot establish who wins on this account’s projects. [RouteLLM](https://arxiv.org/abs/2406.18665) gives evidence for preference-informed routing in a different setting. Its trained routers and savings do not transfer directly.

Use **eligibility first, measured performance second**. Filter by allowed account, exact catalog pair, input type, tool scope, available context, deadline, quota, role separation and explicit user pins. For a supported candidate with little evidence, display the task-fit rule and sample count. Allow exploration only on low-risk, budgeted cases. A new model revision must establish its own record. Never improve reported performance by discarding blocked or expensive cases.

**Proposed calibration trial.** Use sanitized, reproducible tasks with known expected results. Include a missing-source case, two conflicting project decisions, an invalid roster, a multibyte boundary, a UI regression and a deliberately failing test. For each role, compare two to four eligible routes on identical inputs at matched settings. Score a blind, held-out set after fixing the routing rules. Rotate order and report paired differences with uncertainty. Keep the reference route if the comparison is inconclusive. Test routes over time within an explicit call budget. Do not run every pairing on the user’s live requests.

| Decision | Evidence to collect | What would change the decision |
|---|---|---|
| Is delegation useful? | Accepted task outputs tied to final evidence IDs, required tasks blocked, independently verified claims, corrections and reverts | More assignments without better verified outcomes do not justify expansion |
| Which effort wins? | First-pass test or rubric acceptance by model, effort, role, difficulty and version, plus queue delay, inference time, usage and retries | Prefer the lowest effort meeting the quality target. Escalate only on evidence of a gap |
| Is the lead doing too much? | Separate planning, lead editing, specialist, native child and workspace invocations. Report output-token share only when coverage is known | Required tasks with no accepted specialist output trigger a replan or an explicit blocker. A token percentage alone never blocks delivery |
| Does shared memory help? | Source precision, corrected-fact recall, correct abstention, unauthorized disclosures and stale reads | Any cross-project leak or stale fact used as verified halts rollout |
| Does the service remain controllable? | Admission waits, provider failures, deadlines, late events, duplicated actions and cancellation | No new starts after stop, no duplicate writes and no concealed reroutes |

Keep separate counters for requested, queued, admitted, submitted, returned, accepted and cited. Record observed usage only when exposed by the adapter. Native Codex subagents may exist inside the workspace. Tag them separately where observable and avoid counting an ExUI task and its child as the same contribution.

## Scale and operating cost

A useful company view has four levels. **Your dashboard** shows objectives, decisions needed, budget and stalled dependencies. **Ten departments** group demand and ownership. **Squads** show task dependencies, handoffs and reviews. **An assignment** shows its role, model, effort, provider, access and evidence. A roster of 1,000 logical specialties can stay idle for free. Active provider calls consume quota. The prototype directory is generated from ten departments, ten role types and ten subjects. It does not claim 1,000 independently trained agents.

There is evidence for selective scaling. [Google researchers’ evaluation of agent architectures](https://arxiv.org/abs/2512.08296) found gains on separable tasks and losses on some sequential tasks. [Anthropic’s research system](https://www.anthropic.com/research/multi-agent-research-system) observed roughly fifteen times chat token use for its multi-agent workloads. That multiplier is specific to their measurements. No ExUI cost or speed estimate follows from it.

For planning, count lead calls, worker attempts, peer consultations, resumed work, workspace turns and verification separately. A routine current team turn with one specialist has four top-level invocations before extra tools or native subagents. The example complex workflow has twelve planned stages. A single extra retry adds one attempt. Do not assign monetary values without actual plan terms and usage. Set per-goal call, time and input budgets before planning, reserve room for review, stop when an exhausted provider has no permitted route, and keep queues fair across active projects.

### What the scheduler experiment proved

The [executable simulation](stress.mjs) runs two graph sizes × four scenarios × 64 deterministic seeds, **512 runs**. Each group contains ten stages including a question, answer, resumed owner, workspace integration and two checks. Model slots are released during waits. We tested six shared advisory slots with ceilings of three per provider and one additional serialized writer. The split is a test choice. Production concurrency should start from measured account limits. [Complete results](stress.json)

| Scenario, 1,000 stages | Observed outcome across 64 seeds |
|---|---|
| Normal | 900 advisory starts, 100 serialized workspace stages, 100 resumed owners, all stages complete |
| Repeated throttling | 1,027–1,092 advisory starts including 127–192 retries, 100 workspace stages, all stages complete |
| Persistent helper failure | One failed after three attempts. Six downstream stages were blocked. 993 completed, including 99 workspace stages |
| Early cancellation | Six advisory starts before stop. Zero subsequent starts or writes. One to five late results ignored |

Cycle and unknown-prerequisite checks also passed. Time is in artificial ticks. Transient failures clear by the third attempt. The simulation does not model a 1,000-person organization’s accuracy, sustained service outage, provider pricing, real database recovery, live parallelism or OS process cleanup. The writer is modeled separately. A deployed Codex writer must also count against actual ChatGPT usage.

### Failure and recovery contract

Persist a run revision, task ID, immutable attempt ID, dependency edges, artifact references, policy epoch, lease expiry and cancellation generation. A claim transaction should admit only ready work under the current generation. Never hold a permit while waiting for peer help, user approval or retry backoff. Return provider capacity on every terminal event. Apply retry delays with jitter and a deadline. Bound attempts separately from semantic revisions.

A stop transaction fences future starts and retries before interrupting active CLIs. Late results cannot publish or repopulate memory. On restart, recover unfinished read-only work only if still in scope. An uncertain write enters reconciliation until the actual diff, test receipt or external side effect is inspected. A review failure must never repeat a completed change. Show the preserved workspace result and all unresolved checks. Keep one writer per project initially. Separate worktrees can follow only with verified matching permissions, explicit integration and conflict handling.

## Implementation sequence

Each increment is independently reversible. Keep the old team protocol and existing stored reports readable. Keep private data out of logs. All steps below are proposed for ExUI, separate from this study.

| Order | Files and responsibility | Release test |
|---|---|---|
| 1. Make delegation truthful | Extend `team/mod.rs`, `orchestration.rs`, `providers.rs`, `reports.rs` and `team-report.tsx` with IDs, separate wait time, typed results and retained artifacts. Add task references to credits and ratings | Repeat the blocked and end-marker probes. No blocked report counted as success. Required end markers reach authorized readers or explicitly block the check. Two jobs on one model retain distinct ratings |
| 2. Route by work | Version the shared catalog in `control/probe.rs` and `claude/codex/mod.rs`. Add effort to the plan and wire format. Update `web/lib/agent-team.ts`, `web/app/page.tsx` and `web/features/session/agent-team.tsx` | New team editor offers Neon first. Preserve saved Astra, solo, pinned workers, native commands, queue settings and original workspace effort. Validate live refresh, unsupported choices, route drift and quota exhaustion |
| 3. Supply project evidence | Add scoped records and permission checks beside `team/context.rs` and `store.rs`. Connect deletion and trust changes to `cui-server/src/api/sessions.rs` and `workspaces.rs` | In disposable projects, capture the actual outgoing packets to both mock adapters. Verify allowed facts, revoked consent while waiting, changed files, conflicting updates, deleted sessions, fork boundaries and injected instructions |
| 4. Close the loop | Add a bounded dependency scheduler to `team/`. Integrate with `claude/codex/teams.rs`, `events.rs` and `approvals.rs`. Pass scoped diffs and checks through a structured post-work review | Confirm a failed producer cannot satisfy its own verification. A pending approval starts no work. An approved continuation retains the team only under an explicit continuation setting. A rejected patch stays unresolved |
| 5. Scale after validation | Add persistent tasks, fair provider queues, receipts, department views and drill-down. Regenerate Rust-derived client types. Extend `team/tests.rs`, `scripts/team-smoke.mjs` and UI fixtures | Repeat the synthetic cases against the Rust scheduler, inject process loss before and after the write receipt, test restart with a disposable database and verify view-only access, cancellations and queue recovery |

A safe rollback disables new scheduling, allows authorized active work to finish or be cancelled, retains prior reports and blocks replay of uncertain writes. The existing team controller remains selectable during the transition. The first investment should be the evidence and acceptance contract, followed by effort-aware routing and scoped memory. Broad permanent workspace credentials for every specialist would increase the impact of a mistake without resolving missing evidence.

## Reproduce the study

Open [Team lab](index.html) locally. The browser reads the included snapshot and sends no requests to an account. The example assignments, policy replay, model preference rules and scheduler are separate demonstrations. No one-click deployment or account changes are included.

From the study directory with Node 24, run the following checks. The second and third write JSON to standard output for comparison with the bundled results.

```sh
node check.cjs
node project-memory.mjs
node stress.mjs
```

For the baseline only, from the ExUI root with its matching release, run the commands below. The probe uses temporary local test data and loopback fixtures. It will reject a different binary or changed harness. It does not send a hosted model prompt.

```sh
shasum -a 256 -c docs/research/neon-team/evidence/sources.sha256
EXUI_CODEX_BIN="$(command -v codex)" TMPDIR=/tmp node docs/research/neon-team/evidence/probe.mjs
```

[Browser checks](evidence/ui-check.js) were run with the Playwright CLI against a disposable loopback server at 390 and 1,360 CSS pixels. The tests cover lead and effort changes, peer help, review sequencing, memory withdrawal, the single-call example, role filters, unsupported effort, cancellation results and the historical counts. [Browser and local verification record](evidence/verification.txt)

Rebuild the two offline HTML views with `python3 assemble.py` using Python 3.10 or later and Pandoc 3.9. The generator uses only the included research inputs.

The live app remained on 0.3.1. No application source, live defaults, credentials, approvals or deployments were changed. Private notebook entries were excluded from the prototype. Ranking, persistent shared memory, the new UI and large-scale execution are not yet live.
