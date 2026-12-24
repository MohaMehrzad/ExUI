# Codex integration

The production adapter lives under `crates/cui-engine/src/claude/codex/`. It speaks newline-delimited JSON-RPC over private stdio to `codex app-server --stdio`. The implementation was checked against the installed CLI 0.179.0 schemas and exercised with a loopback Responses provider. See the [Codex app-server reference](https://developers.openai.com/codex/app-server/).

| Action | Native operation |
|---|---|
| Start a chat | initialize, initialized, thread/start |
| Resume or branch | thread/resume or thread/fork, optionally beforeTurnId |
| Send, guide or stop | turn/start, turn/steer, turn/interrupt |
| Model, reasoning effort and permission changes | model/list, thread/settings/update |
| Review and compact | review/start, thread/compact/start |
| Stream and complete | turn and item events, assistant text and reasoning summaries, turn/completed |
| Commands, files and added permissions | item/commandExecution/requestApproval, item/fileChange/requestApproval, item/permissions/requestApproval |
| Questions and forms | item/tool/requestUserInput, mcpServer/elicitation/request |
| Session panel | turn/diff/updated, turn/plan/updated, thread/tokenUsage/updated, file and agent items |
| Plan usage | account/rateLimits/read, account/rateLimits/updated |
| MCP and extensions | mcpServerStatus/list, config/mcpServer/reload, skills/list, plugin/list |

The bridge verifies the returned thread ID and working directory. Commands, follow-ups and settings updates are tracked independently. Queued sends wait for the settings acknowledgement. A failed change cancels queued sends and an ambiguous settings timeout closes input. Unsupported client requests are declined. An explicit denial note steers the active turn. Approval of a completed plan sends a new implementation instruction under the chosen workspace mode. Plain denial stops the plan workflow.

## Agent teams

Version 0.4.2 uses `team.directChat: true` together with `workspaceOnly: true`, an explicit workspace, a limit of one, empty workers and no sharing for direct Antigravity and single-message Astra submissions. Direct chat suppresses all advisor calls. The previous exchange is available only between consecutive direct Antigravity turns with the same model. Automatic follow-ups omit the direct flag and discard Astra. Other GPT selections use normal Codex session controls.

`GET /api/control/agent-team?preview=true` returns the last saved Antigravity catalog labels or null. These labels only populate the picker. The live catalog includes `google.installed` to distinguish a missing CLI from a service outage.

The optional `team.workspace` object carries a per-message `model` and nullable `effort`. Omitting it selects `gemini-4-neon-xhigh` regardless of solo settings. Gemini and Claude require a direct catalog ID and no separate effort. Explicit Astra workspace requests require an advertised `xhigh`, `max`, `ultra` or `persistent` effort. Missing models, unsupported efforts and exhausted reported allowances stop dispatch. Lead fallback never changes the executor. GPT choices use both model settings on the native `turn/start`.

For an Antigravity executor, an ephemeral thread uses a unique loopback Responses endpoint and private tool catalog. The bridge checks the returned provider, model, workspace path and thread identity before submitting. The endpoint sends scoped context and bounded tool feedback to the selected `agy` model, with at most 64 inference steps. Each step yields one native tool request or the final answer. The native sandbox and approvals apply to each action. Stops cancel the endpoint and provider job. The parent thread receives the conversation through `thread/inject_items`. ExUI recognizes the marked message IDs and joins local file changes by session and turn. No provider or catalog configuration is written to the user's profile.

`team.workspaceOnly: true` is for direct follow-ups. Send the current lead, a limit of one, empty workers, disabled mention sharing and optionally a routine workspace. Other team options must be absent. The bridge retains the writer lock and trust checks and skips all advisor calls. The automatic specialist pool excludes `gpt-6.3-astra` during planning, dispatch, replacement and verification. Explicit lead, fallback and specialist settings still apply in delegated turns.

An optional `team` object on session creation, message submission or a fork carries `lead` (`astra` or `neon`), `limit` (1–6), `workers` (empty for automatic assignment) and `shareMentions`. Version 0.4.0 adds optional `efforts` for pinned GPT models, `fallback` for an automatic Neon team, `shareChanges`, `roleIds` and `maxCalls`. The server validates IDs and mutually exclusive settings. Omit `team` for normal Codex operation. The generated TypeScript bindings track the Rust types. Team progress is available through the existing authenticated event stream and reconnect snapshot.

- `GET /api/control/agent-team` returns the supported leads, worker limit, Antigravity catalog, optional quota readings and aggregate model outcomes. The `google.models` array contains eligible Gemini, Claude Opus and Claude Sonnet variants. `google.limits` contains Gemini windows. `google.claudeLimits` contains the Claude windows, including the CLI group “Claude and GPT models”. Either array can be empty. `GET /api/control/models` supplies visible GPT models. Each native workspace uses its own paged model catalog. Preflight refreshes both catalogs. It excludes nested orchestrator presets, route mismatches, unavailable efforts and windows reporting zero allowance.
- `POST /api/sessions/{id}/team-rating` accepts a turn ID, message ID, model, optional `taskId` and nullable `helpful` vote. A repeated model requires a task ID. ExUI updates completed assignments only. Repeated identical votes preserve the revision. Older history pages cannot overwrite a newer rating for the same answer.
- `GET /api/control/team-memory?project=...` returns the current profile and checkout ledger, scope token and revision. `POST` on the same path also requires the returned `scope` in the query and `expectedRevision` in the JSON body. The `action` discriminates `policy`, `preview`, `save` and `delete`. See the [generated request types](../web/lib/types/generated/ProjectMemoryChange.ts). Stale mutations are rejected. Configuration access and project trust are required.
- The planner emits structured assignments with one-based backward dependencies. The dispatcher generates turn-local IDs such as `T1` and enforces readiness. Advisors return `outcome`, `report`, `evidence` and `question`. Only a complete result with evidence can become `done`. `request_changes` yields an unresolved objection, carried separately from usable reports. Lead credit uses task IDs. A model ID is accepted for backwards compatibility only when unambiguous.
- Optional `receipts` are in reservation order. `plan` and `synthesis` identify the lead. Each specialist retry gets another entry under its task ID. A returned response may still be rejected. Missing usage or effective effort stays unknown. Neither these counters nor the duration include native workspace tool usage.
- Advisor threads use `ephemeral`, `isolatedDynamicTools`, empty environments and no dynamic tools. The Codex app server must confirm isolation and the requested model and provider before the prompt is written. The workspace gets separate `application` and `untrusted` additional context entries. An empty map clears those directives on return to ordinary turns.
- Gemini, Opus and Sonnet assignments use the exact catalog ID with `agy --model` for text-only calls, and `agy acp --stdio --sandbox` when image attachments are present (since `stream-json` accepts text blocks only). GPT assignments use Codex. Antigravity starts in a private folder. For text calls, ExUI verifies `init` before sending a single JSON user event on stdin. For image calls, ExUI verifies `promptCapabilities.image`, available model membership, `session/set_model`, and `session/set_mode("plan")` before sending `session/prompt` with inline `image` blocks, and rejects any tool or permission request. Discovery falls back to `agy acp` (`session/new`) if `agy models` encounters a transient backend failure, and planned turns reuse the discovered catalog while refreshing quota usage before workspace execution. The lead uses a JSON schema for both planning and review. See [Google’s headless protocol](https://antigravity.google/docs/cli/headless/), [model guide](https://antigravity.google/docs/models/) and [permission rules](https://antigravity.google/docs/permissions/?tab=cli).
- Each advisor call has a ten-minute inference deadline after obtaining a slot (up to 30 minutes queue wait time). The service runs at most six concurrent advisor calls with a ceiling of three per transport. One slot per transport remains available to non-leads. A quota response may trigger a shared cooldown. Each task graph runs at most six rounds. Preparation has a 60-minute window with a 55-minute graceful specialist cutoff (proceeding to the workspace with any completed production reports instead of discarding them), and review times out after 45 minutes. The Antigravity loopback workspace provider sets `stream_idle_timeout_ms` to 660,000 ms (11 minutes). Up to two transient/rate-limit/incomplete retries and one malformed-response retry, plus effort escalation, reassignment and peer question per applicable task all draw from the same turn budget. The native workspace has its existing lifecycle. Cancellation drops the pending jobs and signals their process groups. An advisor error never triggers an automatic replay of workspace actions.
- Reports are joined by native session, turn and final answer IDs. Original Codex files remain native. A local marker precedes submission. It is cleared transactionally on save. A partial checkpoint precedes final review. Resume requires a surviving, eligible completed answer before handing its summary to a new team. A withheld answer blocks reuse of an older summary. A rolled-back answer no longer counts as present. Markdown export includes the native answer and review.

The [team guide](AGENT-TEAMS.md) covers usage, limits and data sharing. The [native team smoke test](../scripts/team-smoke.mjs) runs the installed Codex CLI against loopback Responses and a synthetic Antigravity CLI in a temporary home.

## Reasoning effort

ExUI uses the installed CLI’s paginated `model/list` response and its per-model `supportedReasoningEfforts`. When no model is selected, it consults `config/read` for the chosen workspace, then falls back to the catalog default. Untrusted folders use the neutral profile until trusted. Custom models outside the visible catalog remain subject to CLI validation.

For live changes ExUI waits for Codex to accept `thread/settings/update`. Both it and `turn/start` carry the effort in `effort` and `collaborationMode.settings.reasoning_effort`. The last surviving turn’s context supplies the model and effort after reopening a stopped chat. A failed setting change cancels queued follow-ups.

The Codex session effort and the provider’s reasoning depth can differ. In the isolated CLI 0.179.0 tests, Astra 6.3 recorded `ultra` in the native turn context while the local Responses endpoint received `xhigh`. The local Codex model metadata describes Ultra as including automatic delegation and lists `xhigh` as its multi-agent reasoning depth. The test checks the native context independently of the picker.

## Plan usage

The bar and Control Center share the same account reading. ExUI uses the `codex` bucket when present, with the compatible single-bucket response as a fallback. Only reported windows appear. A new reading can arrive via the authenticated event socket without subscribing to a conversation. Sparse notifications keep compatible timing fields, and a window omitted from an update keeps its original observation time. The server shares concurrent reads and caches them for up to five seconds within a window. Account changes clear the snapshot.

Visible workspaces poll every 30 seconds and recheck on reconnect, return to the tab and reset. Times are local to the viewer. ExUI converts the reported Unix reset time in seconds to milliseconds and subtracts the window duration to estimate its start. The forecast divides the elapsed time at the measurement by the fraction used, then adds that interval to the start. This average includes idle time. An estimate after the scheduled reset is replaced by the reset date. A half percentage point on either side of a reading is used to flag estimates where rounding could change which event comes first.

A forecast requires a valid start, at least one minute of elapsed time and a nonzero reading. Disconnection, an expired estimate and measurements older than 90 seconds suppress predictions. After a reset the old allowance disappears until Codex reports the next one. The bar never infers permission to send a request. Local history tokens and conversation context counts are separate from plan percentages.

## Provider differences

- Persistent command permission uses only the amendment offered by Codex for the pending request. The browser cannot supply an arbitrary replacement command prefix.
- MCP forms support primitive fields. Use the interactive terminal for URL verification or unsupported prompts. Some account and device actions need a browser sign-in.
- Usage reflects reported tokens and available rate limits. Dollar amounts are omitted when unavailable. Only exposed reasoning summaries are displayed.
- File rewind reverses supported ExUI-recorded patches. It cannot reconstruct missing history, arbitrary shell actions, external services, binary changes or paths outside the workspace.
- Hooks, rules, instructions and extensions use Codex formats and scopes. Provider-specific extensions need their own Codex-compatible counterparts.

## Test boundaries

`fixtures/codex/` exercises the adapter. The inherited `fixtures/protocol/` and `tools/fake-claude` exercise normalized UI events and unusual failures offline. The compatibility mode is selected only when the resolved executable is the test fixture. The signed launcher contains no fixture executable. `scripts/native-harness.mjs` instead starts the installed Codex CLI with a disposable home and deterministic local provider. The native tests verify actual tool execution, filesystem state and cancellation decisions without using account quota.
