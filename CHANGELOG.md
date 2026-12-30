# Changelog

All notable changes to ExUI are documented in this file.

## [ExUI Native 0.1.2](https://github.com/MohaMehrzad/ExUI/releases/tag/native-v0.1.2) — 2026-12-30

- [Review tool activity](macos/README.md#reading-code-and-tool-activity) in compact groups between replies. Open an action to see its input, result and exit status. Long groups can show just the failures.
- Select, wrap, search and copy code in the Mac window. Replies, file edits and Git patches share the same code view. Large logs start with a bounded preview.
- Scroll back during a reply or open a detail to read at your own pace. Loading older messages keeps the previous page boundary in view. Folder choices survive hiding the sidebar.

## [ExUI Native 0.1.1](https://github.com/MohaMehrzad/ExUI/releases/tag/native-v0.1.1) — 2026-12-29

- First public SwiftUI preview for Apple silicon Macs running macOS 26 or later. [Install the DMG](macos/README.md#install-the-dmg) alongside the browser launcher. The app is ad hoc signed and has no Apple notarization.
- Use Apple Liquid Glass controls for chat, search, the board, agent teams, project memory, comparisons and rewind. The native app connects to the same ExUI 0.5.6 Rust service and saved conversations as the browser.
- Choose **Full access** with explicit confirmation in the local permission picker. **No prompts** retains workspace limits. See [permissions](macos/README.md#full-access) and [current limitations](macos/README.md#scope-and-limitations).

## [0.5.6](https://github.com/MohaMehrzad/ExUI/releases/tag/v0.5.6) — 2026-12-27

### Interface

- The sidebar, usage meter, tools, session panel and message box float over one shared background. The title and controls share a row on wide screens.
- Messages fade under the controls while scrolling. Alerts, approval requests and queued messages keep their own space. Solid mode and high contrast keep the reading area separate.
- Clearer glass is available in **Control Center → Appearance → Liquid Glass**. The renderer samples only decorative artwork.

### Fixed

- Keep the latest reply in view when the screen rotates, the session panel resizes or a response changes height. Scrolling up still pauses following.
- Keep menus and sheets legible when a browser reports support for background blur but skips the effect.
- Start offline setup in the signed-in workspace so the one-time sign-in redirect cannot interrupt installation.

## [0.5.5] — Unreleased

### Interface

- Use [Liquid Glass UI 4.0.5](https://liquidglass.onemorethink.dev/) for the message box, buttons, menus, dialogs, settings and session controls. The renderer ships with ExUI and works offline.
- Choose Auto, Liquid, Frosted or Solid in **Control Center → Appearance**. Existing Glass selections open as Liquid. Auto follows the device’s transparency preference.
- Drag the lens across a single row of appearance choices, or select an option directly. Wrapped rows, keyboard navigation and touch scrolling stay available. Reduced motion, high contrast and devices without WebGL2 retain usable controls.
- Limit the glass backdrop to decorative artwork. Drafts, files and conversation text stay outside the renderer.

### Fixed

- Keep the focused appearance choice and the saved selection together on quick arrow-key presses.
- Cancel a dragged switch when its setting becomes unavailable. A rejected change returns to the saved position.
- Avoid a WebKit startup stall when notification permission is pending. ExUI still checks for stale subscriptions on the Mac.

## [0.5.4] — Unreleased

### Interface

- Start with a folder and an editable example. Getting started explains sessions, file access, and the actions available on a view-only device.
- Search settings by task. Use Options for model, team and permission choices on narrow screens. Review a requested change alongside its decision buttons and your draft.
- Choose automatic, glass or solid surfaces in Appearance. The interface respects high contrast, reduced motion, and larger text.
- Keep the composer accessible above a phone keyboard. When ExUI loses contact with the Mac, the offline page checks for reconnection and reopens the original address.

### Fixed

- Keep chat history, plan decisions, pending input, team results and model choices consistent across reconnects, forks, provider changes and restarts.
- Protect local edits during rewind, permission changes, project switches and concurrent Control Center saves. Preserve ordered MCP arguments and reject edits based on an older registration.
- Handle failed, delayed and cancelled commands, team work and plugin jobs. Separate pending sign-ins from account, settings and model checks.
- Close revoked device connections, drain terminal output and refresh notification and account state.
- Protect active installations during restart and login-item changes. Preserve saved work during trial recovery, keep failed versions blocked across launcher replacements and retry sign-in during shutdown.

### Verification

- Isolate test profiles and command-line fixtures. Exercise recovery, permissions, history, native provider adapters, desktop and phone interactions using disposable workspaces.

## [0.5.0] — 2026-12-24

### Added
- **Native Google Antigravity (`agy acp --stdio`) Runtime**: Antigravity now runs directly as a first-class persistent session peer alongside `codex app-server --stdio`, replacing the fake-Codex JSON loopback adapter (`antigravity.rs`). Delivers real token-by-token streaming (`agent_message_chunk`, `agent_thought_chunk`), native Antigravity tools (`run_command`, `read_file`, `edit_file`, `write_file`, search, MCP, skills), native inline base64 images, live `usage_update` context window metrics, interactive permission cards (`session/request_permission` → Allow / Allow Always / Deny), instant graceful `session/cancel`, and persistent `session/load` resume across ExUI restarts.
- **Seamless Cross-Model & Cross-Engine Continuity Ledger (`claude/continuity.rs`)**: Switching models inside one chat and project now gives the next model full context of what happened so it understands the process and picks up seamlessly:
  - **Gemini ↔ Claude**: reuses the exact same live persistent `agy acp` session via `session/set_model` with 100% native KV-cached history.
  - **Codex (GPT) ↔ Antigravity (Gemini/Claude)**: tracks every completed turn in a persistent per-session ledger in `app.db` (user prompts, files created/edited/deleted with diff line stats, commands run with exit codes and output tails, assistant answers, and team plans/findings, plus automatic secret redaction and Codex rollout hydration for pre-0.5.0 chats) and delivers bounded, delta-tracked `<exui_chat_continuity>` handoffs with zero duplication.
  - **Forks**: branching a chat at an earlier turn truncates the ledger cleanly before the branch point so future turns never leak.
- **Native Antigravity File Diffs & Rewind**: Generates `git apply --reverse`-compatible unified diffs from native ACP `diff` blocks (`claude/agy/diff.rs`), powering both ExUI's **Changes** panel and **Rewind** checkpoints on Antigravity turns.
- **Standalone Antigravity-Only Mode (`claude/agy/standalone.rs`)**: ExUI now runs cleanly on Macs with only `agy` installed (without requiring `codex`), persisting indexed JSONL transcripts in `~/Library/Application Support/ExUI/agy-sessions/` with full search, sidebar history, resume, export, Trash, Changes, Rewind, and Antigravity Agent Teams. `exui doctor` now reports both Codex and Antigravity status.

## [0.4.9] — 2026-12-24

### Fixed
- Allowed genuinely masked/redacted CLI tokens in `safe_text()` (such as `gh auth status` printing `- Token: gho_************************************` or `github_pat_****...`, `sk-proj-****...abcd`, `••••••••••••`, and `********1234`), preventing false-positive `"Possible credential in workspace context"` aborts when running GitHub CLI commands. Real and partially exposed tokens (`> 4` unmasked characters) remain strictly blocked.

## [0.4.8] — 2026-12-24

### Changed
- Removed the hard 64-tool-step cap on Antigravity workspace executors (`Route::generate`); long runs now continue until the task completes or you press Stop. Repeated/stale step replay rejection remains enforced.
- Changed `agy --print-timeout` from `180s` to `0s` in both `WorkspaceSession::start` and `start_google_stream_json` so ExUI's 10-minute per-call inference timeout is the sole timeout instead of `agy` prematurely killing slow turns at 3 minutes.

### Fixed
- Fixed a rolling `> 192 KiB` tool-history rollover bug in `antigravity.rs`: `sent_history_len` now tracks the untrimmed `total_entries` count instead of trimmed `history.len()`, preventing warm workspace sessions from receiving an empty `[]` delta prompt on long runs. Also guaranteed the most recent tool entry is retained even if a single entry exceeds 192 KiB.

## [0.4.7] — 2026-12-24

### Changed
- Raised per-call advisor/workspace inference timeout from 3 minutes (`185s`) to 10 minutes (`600s`) so `xhigh`/`ultra` reasoning models and large contexts complete without premature timeouts.
- Raised provider queue admission wait limit from 4 minutes (`240s`) to 30 minutes (`1800s`) so wave-2 specialists waiting behind `PROVIDER_LIMIT = 3` never time out in the queue.
- Added `"stream_idle_timeout_ms": 660_000` (11 minutes) on the Antigravity loopback Codex provider so Codex's HTTP stream client never disconnects before ExUI's 10-minute inference timeout.
- Raised team preparation window from 15 minutes to 60 minutes (with a 55-minute graceful specialist cutoff) and team review window from 12 minutes to 45 minutes.

### Fixed
- Added graceful specialist deadline handoff (`Graph::run_with_deadline`): if the specialist window expires while at least one production specialist has finished, ExUI marks unfinished tasks as **Stopped** and proceeds to the workspace with all completed reports and a visible warning instead of throwing away completed work.

## [0.4.6] — 2026-12-23

### Added
- Adaptive `prefer_acp` circuit-breaker (10-minute window) in provider admission so Antigravity requests switch directly to `agy acp` after a pre-egress `stream-json` startup fallback.
- Dedicated `STREAM_JSON_INIT_TIMEOUT` (15s) and `ACP_INIT_TIMEOUT` (35s) startup budgets with a fresh 185s inference timeout after fallback.

### Changed
- Completed `request_changes` review tasks now display calmly as **Changes requested** with a **Review findings** banner (`Blocked: 0`) instead of appearing as blocked/failed assignments.
- Initial `agy models` discovery timeout lowered to 12s (final retry 30s), with automatic fallback to `probe_models_via_acp` marking ACP preferred when it rescues discovery.
- Added automated macOS Apple Silicon GitHub Release workflow, `CONTRIBUTING.md`, `CHANGELOG.md`, and issue/PR templates.

## [0.4.5] — 2026-12-23

### Fixed
- Classified transient pre-`init` Antigravity `503` startup responses (where `agy --no-server` falsely reported models as unrecognized) as retriable startup failures instead of non-retriable rejections.
- Added automatic pre-egress fallback from `stream-json` to `agy acp` in both advisor dispatch and workspace execution, with retry backoff.

## [0.4.4] — 2026-12-23

### Added
- Persistent warm `WorkspaceSession` per turn reusing a single isolated `agy` process across workspace tool steps for both `stream-json` and `acp`.
- Separated transport retry budgets (2 retries) from JSON-format retry budgets (1 retry) and surfaced receipt error details and failed elapsed time in the Team report timeline.

### Fixed
- Reduced false positives in Project Memory secret guards (`reasoning_token:`, `max_output_token:`, `cancel_token:`, `Authorization: ...`, `bearer authentication`) while retaining real-secret and canary rejections.
- Kept dependent `review` tasks runnable when at least one producer succeeds (recording `blockedDependencies` metadata) instead of cascade-blocking.
- Added transient 503/stall classification, bounded non-blocking stderr draining, and `text_delta` stream fallback.

## [0.4.3] — 2026-12-23

### Added
- Inline image attachment support for Google Antigravity (`agy acp` `image` content blocks) in both direct chat and Agent Teams, plus native Codex `input_image` forwarding and persistence.
- Enabled image uploads in the composer across GPT, Gemini, and Claude models, including image-only requests.
- `probe_models_via_acp` discovery fallback when `agy models` fails.

### Fixed
- Skipped redundant mid-turn `agy models` discovery after planning (`Catalog::refresh_executor_after_plan`).
- Added graceful degradation for optional verification steps and automatic synthesis retry.

## [0.4.2] — 2026-12-23

### Added
- Direct chat model selector beside the permission mode supporting Gemini, Claude (via Antigravity), and GPT (via Codex), defaulting to **Neon XHigh** when Antigravity is installed.
- One-message **GPT-6.3-Astra** override at Extra high or above for difficult workspace requests.

## [0.4.0] — 2026-12-23

### Added
- **Neon XHigh** default Agent Team lead with task DAG scheduling, dependency forwarding, and independent cross-family review.
- **Role Directory** with 100 or 1,000 specialties across 10 departments.
- **Call Timeline** tracking planning, specialist attempts, consultations, and synthesis.
- Opt-in **Shared Project Memory** with anchored file digests, expiry, secret-guard filtering, and staleness detection.

## [0.3.1] — 2026-12-22

### Added
- **Claude Opus 5.5** and **Claude Sonnet 5.5** (Low, Medium, High) specialists through the Google Antigravity sign-in alongside Gemini and GPT.
- Separate five-hour and weekly quota tracking for Gemini and Claude Antigravity groups.

## [0.3.0] — 2026-12-22

### Added
- **Agent Teams** orchestration with **Astra 6.3** and **Neon XHigh** leads, parallel execution for up to six specialists, team reports, usefulness ratings, and Markdown export.

## [0.2.0] — 2026-12-21

### Added
- Signed automatic **ExUI updates** (`Control Center → Advanced → ExUI updates`) with Ed25519 manifest verification, idle gating, `app.db` snapshots, and automatic startup rollback.

## [0.1.0] — 2026-12-19

### Added
- Initial macOS local workspace for Codex CLI with single self-contained Rust binary and embedded Next.js UI.
- Live quota usage bar and burn-rate reset forecasting, model-specific reasoning effort controls, Rewind file change previews, Try Several Ways parallel Git worktrees, Control Center, interactive terminal, and remote device pairing.
