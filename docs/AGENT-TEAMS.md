# Agent teams in ExUI

Use **Agent team** beside the composer to let Astra 6.3 or Neon XHigh plan a request, assign specialists and review the answer. The chat keeps its conversation and file edits when you switch executors. Existing chats start in solo mode until you choose a team.

## Direct chat

Leave **Agent team** off. Open **Model** next to the permission mode. On a Mac with Antigravity installed, both new and existing chats default to **Neon XHigh** unless you picked a different direct model in ExUI. Home and individual chats remember their choices separately. **Use default** resets the choice. Select **GPT-6.3-Astra** and **Extra high** or above. ExUI keeps the model and effort across messages, retries and reloads until you change them. New chats inherit the Home choice. Cancelling a trust prompt leaves the selection intact. When only Codex is installed, changing the effort on a model inherited from history also saves that choice. The effort menu’s **Default** clears the previous effort override.

Direct chat skips team planning and review. Gemini and Claude run directly over a persistent native **`agy acp --stdio`** session with real token streaming, native workspace tools, inline base64 images, live context usage, interactive permission prompts, and `session/load` persistence across restarts. Switching between Gemini and Claude inside one chat reuses the exact same live ACP session via `session/set_model`. Switching between Codex (GPT) and Antigravity (Gemini/Claude) automatically passes a bounded, secret-redacted continuity handoff (prior prompts, files edited, commands run & exit codes, and assistant outcomes) so the next model picks up seamlessly. ExUI also works in standalone Antigravity-only mode when `codex` is not installed.

The menu can show saved model names while Antigravity checks access. If discovery fails, choose **Retry loading Gemini and Claude**. ExUI checks availability again before execution. A failed check stops the request.

## Start and switch

1. Sign in with `agy login` for Antigravity and `codex login` for ChatGPT. With Antigravity alone, choose Neon with available Gemini or Claude specialists. GPT assignments require Codex. Keep account keys and tokens out of ExUI.
2. Open **Agent team** in a chat. For a default on new chats, use the home composer or **Control Center → Agents**. **Refresh model catalogs** checks the installed CLIs without submitting a task.
3. Choose **Use team** with **Neon XHigh** selected or switch to **Astra 6.3**. Automatic assignment starts with up to six specialists. Choose **Role directory** for specific duties or **Choose models** for an exact roster. Enabling **Allow Astra 6.3 XHigh to lead if Neon is unavailable** permits a visible switch during automatic planning. A Google outage can leave only GPT specialists. When neither lead is available, ExUI stops.
4. Send a text request. To follow progress, open the status above the composer. Open **Team report** on the answer for the plan, assignments, reasons, individual reports, timing and warnings. Expand **Original workspace answer** when the lead rewrote the reply.
5. Select the lead above the composer to switch. If the next lead was pinned as a specialist, the old lead takes that slot. **Save team** affects future sends. Active and queued requests keep their original settings. Choose **Use solo** to stop delegating future messages.

Team choices are local to this browser and saved separately for each chat. If browser storage is unavailable, they last only in the current tab. Control Center changes the new-chat setting. It leaves open conversations alone.

[Automatic assignment](previews/agent-team.png) · [Opus and Sonnet](previews/agent-team-claude.png) · [Neon with GPT and Claude](previews/agent-team-neon.png) · [Mixed team on a phone](previews/agent-team-mixed.png) · [Six-specialist report](previews/agent-team-six.png) · [Feedback on a phone](previews/agent-report-phone.png)

[Team report](previews/team-report.png) · [Call timeline](previews/team-timeline.png) · [Role directory](previews/team-roles.png) · [Memory preview on a phone](previews/team-mobile-source.png)

The screenshots use disposable test accounts and synthetic results. Your catalogs and quota readings will differ.

## Choose the workspace executor

The **Executor** menu defaults to **Neon XHigh**. Choose any direct Gemini, Claude Opus, Claude Sonnet or GPT model listed by your accounts. Antigravity variants include their effort. GPT models have a separate effort menu when supported. The home selection applies to new team chats. Each existing chat remembers its own choice. **Use default** clears the saved override. If the chosen model disappears or reports an exhausted allowance, sending stops until you refresh or pick an available model.

With Gemini or Claude, workspace execution runs natively over a persistent **`agy acp --stdio --sandbox`** session for the chat (reusing the same live process and ACP session across turns and Gemini ↔ Claude switches, and resuming via `session/load` across restarts). Native Antigravity tools execute directly in the project under your active permission mode (`default`, `acceptEdits`, `plan`, `dontAsk`, `bypassPermissions`), interactive permission prompts appear in ExUI (`session/request_permission`), file diffs are captured for both the **Changes** panel and **Rewind** checkpoints, and cross-engine continuity syncs automatically whenever you switch between GPT and Gemini/Claude. Read-only team advisors still run isolated with `stream-json` → `agy acp` fallback, a 10-minute per-call timeout, a 60-minute preparation window (55-minute graceful specialist cutoff), and a 45-minute review window.

Choose **GPT-6.3-Astra** in **Executor** and select **Extra high** or a higher effort offered by your account. ExUI remembers both settings for this team chat until you choose another executor or **Use default**. Canceling a trust prompt, stopping a turn, or retrying after a failure leaves your selection in place. Active and queued messages keep the settings they had when submitted. Check **Team report → Workspace executor** for the model and requested effort.

The choice is manual. Prompt length, words like “fix,” a failed check and a higher quota after reset never automatically enable Astra. Automatic specialist assignment excludes Astra 6.3, including retries and consultations. To limit Astra calls to workspace execution, keep **Neon XHigh** as lead, turn off Astra fallback and leave Astra out of **Choose models**. Those settings are independent of the executor. Sol and Luna also use your Codex allowance.

In team chats, Changes panel shortcuts use the currently selected executor. Plan approvals and revisions use the executor that prepared the plan. Both skip advisors. Changing the team executor leaves the separate solo **Model** choice intact.

## Use Opus and Sonnet

In ExUI 0.3.1 or later, open **Agent team → Choose models → Claude**. Pick the effort for each model. **Selected** brings your GPT, Gemini and Claude choices together. Review the list and choose **Use team** or **Save team**. Manual choices can include just Opus, just Sonnet, or both under either lead.

For example, with Astra leading, try **Sonnet 5.5 Medium** for implementation proposals and **Opus 5.5 High** for an independent review. To use all three families with Neon leading, add **Astra 6.3** as a specialist. Tell the lead which roles to assign in your request. The lead considers model capabilities and previous results. Treat these choices as starting points for your work.

Both Claude families run through the same Google sign-in as Gemini. You do not need a separate Anthropic key or Claude Code login. Access depends on the [Antigravity model catalog](https://antigravity.google/docs/models/) for the current account. If a variant disappears, refresh, remove the unavailable selection and choose another. ExUI checks the exact model at startup before sharing the assignment.

## Who does what

| Role | How it works |
|---|---|
| Alternate lead | Astra 6.3 uses `gpt-6.3-astra` with `xhigh` reasoning for planning and review. |
| Default lead | Neon XHigh uses `gemini-4-neon-xhigh` directly through Antigravity. Google also lists its own Orchestrator presets separately. |
| Specialists | Select up to six GPT, Gemini, Claude Opus or Claude Sonnet specialists. Independent work runs together. Dependent tasks receive accepted evidence from their prerequisites. Additional tasks can reuse a model under different IDs and efforts. |
| Workspace | The selected executor receives the plan and completed reports as proposals and uses native tools to inspect, edit and verify the project. It defaults to Neon XHigh. Switching leads leaves the executor choice intact. |
| Final review | The lead gets the starting request, any included files, the previous team summary, reports and the workspace reply. It can endorse the reply or produce a revised answer. ExUI retains the original reply. |

**Automatic** normally includes both accounts. Astra assigns at least one Antigravity specialist, which can be Gemini, Opus or Sonnet. Neon assigns at least one GPT specialist. Give Neon at least two specialist slots to let it also choose Claude automatically. The lead uses the assignment type, catalog descriptions and recent outcomes to decide which models to use. **Choose models** restricts the lead to the models you checked. If a selected model disappears, refresh and replace it. ExUI rejects an invalid assignment or unexpected route.

For example, ask the team to “Implement the import and verify that a duplicate row leaves the saved data intact.” If the plan proposes just one owner, ExUI can add independent acceptance checks and a reviewer. This depends on the brief, budget, eligible models and selected limit. For complex automatic work with room for two, the workspace requires evidence from two distinct specialists, including at least one successful producer. A documented objection can supply the independent perspective while remaining blocked. Short greetings and thanks can go straight to the workspace.

**Team report** shows actual activity. Filter departments, open an assignment and follow the dependency links. **Call timeline** lists planning, specialist attempts, consultations and synthesis in dispatch order. Provider delivery alone cannot complete a task. The dashboard shows blocked work and warnings independently of the original workspace answer. The 100 and 1,000 directory settings are searchable job descriptions across ten departments. Browsing them uses no provider calls.

The planner can choose low, medium, high or XHigh where supported. A manual GPT selection exposes further advertised levels such as Max, Ultra and Persistent. For Google, select the model ID with the required level. “Confirmed” stays unknown unless reported by the provider. In particular a CLI can translate a requested effort on the way to a hosted service.

Use **Helpful** or **Missed the mark** on a completed report. Select the same vote again to clear it. **Recent results by role** shows user feedback, the lead’s assessments of which reports contributed, completion and failure counts, and average time for completed reports. The planner sees aggregate outcomes for eligible models from the latest 100 runs with specialist results across this ExUI profile. It is instructed to prioritize your feedback and treat small samples cautiously. No accuracy benchmark or guaranteed ranking is implied.

## Share project knowledge

In an existing project, open **Agent team → Manage memory → Add note**. Save a decision or requirement, optionally attach a project-relative source and up to three related files. To include source text, preview and approve that exact version. Use **Allow both accounts** to share with ChatGPT and Antigravity, including eligible partner models. Custom Codex provider IDs cannot receive a shared pack. **Stop sharing** prevents future dispatch of that pack. Deleting a note or withdrawing access cannot remove material already received or quoted in conversation history.

ExUI isolates notes by local profile and project directory identity. Checkout roots also include checkout and branch identity. Another worktree has its own approvals. Save up to 64 notes with up to 2,000 bytes each. Reapprove changed sources, changed related files or approvals older than 90 days. If two editors change a record, the outdated save fails and the editor must reload before saving. Models cannot change the ledger or approve their own claims.

Each team turn uses up to 12 current notes within a 32 KiB packet. Project memory is separate from private provider history and raw tool output. Task dependencies and one focused peer consultation per owner provide additional context during a turn. Memory-bearing turns omit the automatic next-turn summary. A grant applies to all approved notes in that scope, including future additions.

## Context, access and quota

- Team mode can consume both plans. One normal turn uses a planning call, one call per specialist, the workspace turn and a final review. The workspace can make further tool or model calls. ExUI reserves the last available advisory call for final review before adding optional checks. Antigravity reports separate Gemini and Claude limits via `agy usage --json` when available. Some CLI versions label the Claude allowance “Claude and GPT models”. This is a Google account allowance. The existing Codex usage bar tracks your ChatGPT account. Refresh the picker for current readings. An exhausted reported allowance excludes that route. The advisor budget defaults to 16 calls and can be set from 6 to 32, subject to room for planning, workers and final review. It excludes the native workspace, model discovery and native tools. A shared limit allows six concurrent advisors, at most three per CLI. Throttling can delay other tasks using that CLI. Provider billing, [overage settings](https://antigravity.google/docs/plans/) and retention still apply. ExUI does not enable overages.
- The request, a bounded summary of the last surviving team turn, specialist reports and the workspace answer can cross provider boundaries. The workspace answer can itself contain project details. An isolated specialist does not receive your whole Codex history. If an earlier solo answer matters, include the relevant facts in your new request.
- **Include text from @mentioned files** is off initially. With it on, use `@src/main.rs` or `@"design notes.md"` for up to four relative text files of at most 16 KiB each. ExUI reads them once before delegation. The report lists included paths and warnings. Hidden paths, links, common credential names and unsupported types are skipped. This filter cannot identify every secret. Check the contents before sharing.
- Text for planning is limited to the first 48 KiB of the request. Attached images are sent to both Codex and Antigravity (`agy acp` inline `image` blocks) with restricted tool permissions. Complete specialist reports can reach 256 KiB each, with 512 KiB of combined accepted reports and 2 MiB of advisor prompt text per turn. Oversized results or handoffs raise a visible error or blocked state. A workspace reply above 64 KiB stays intact as the displayed answer. Only an eligible completed turn can supply a short handoff. Use solo mode for material that should stay with the workspace provider.
- **Share change excerpts and command exit status for review** allows an eligible patch and check metadata from that turn to reach the verifier and lead. Command stdout is excluded. Reviewers otherwise work from the workspace reply and permitted starting material. A review of a reply cannot prove a test ran.
- Each advisor starts in a private temporary directory. ExUI requests Codex’s tool-free thread mode and sets Google’s plan mode, sandbox and deny rules. It rejects reported Google tool or subagent steps. Provider CLIs may still retain their own conversations or logs. See [Trust and access](SECURITY.md).
- Team sending and ratings require chat and session-mode access. The project must be trusted. A view-only device can watch and stop. Native `/compact` and `/review` remain Codex operations. **Try N ways** is a separate worktree workflow available in solo mode.

## Recovery

**Stop team** interrupts the current work. A queued team message always starts its own turn. **Queue first** changes order without inserting a new team's instructions into a running turn. When instructions change during workspace execution, ExUI keeps the workspace reply and skips the original final review. Returning to solo clears team directives and preserves the native conversation history.

The preparation deadline includes time spent planning. Five minutes are reserved to hand off eligible completed reports. If planning or every specialist fails, the workspace turn does not start. **Copy request** recovers the text in the live status. If some specialists fail, the workspace receives completed reports with a warning. If final review fails or is stopped, inspect the workspace reply before deciding on further work. ExUI never repeats completed workspace actions to recover a review.

One native team writer can hold an overlapping directory tree within an ExUI process. A competing writer is refused. This protection does not cover other editors, solo chats or a second ExUI service. ExUI records an in-flight marker before submission and a partial answer checkpoint before review. After a crash inspect the native transcript and actual project changes. No unfinished write or review is automatically resubmitted.

Check `codex login status`, `agy models` and `agy usage --json` on the Mac if a lead is unavailable. The server checks its login-shell PATH and `~/.local/bin/agy`. Set `EXUI_AGY_BIN` or `EXUI_CODEX_BIN` to an absolute executable path in the server environment when using a nonstandard install. A model listed by the CLI can still be restricted by a plan or organization.

See [provider protocols](PROTOCOL.md), [local verification](VERIFICATION.md) and [managed updates](UPDATES.md).
