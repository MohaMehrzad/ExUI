# ExUI local release verification

## 0.4.0 Neon orchestration and shared project memory

Local Apple silicon build `80d13c9a791f` on 23 December 2026. The [package digests](SHA256SUMS) cover the new Finder app and CLI. All test profiles were disposable. No managed update was published.

| Check | Observation |
|---|---|
| Discovery | Codex CLI 0.179.0 returned nine visible GPT models with 53 advertised effort choices. Antigravity CLI 1.6.3 returned 15 direct Gemini variants, three Opus, three Sonnet and two excluded native orchestration presets. Both lists matched the [research snapshot](research/neon-team/RESEARCH.md). Discovery made no inference request. |
| Source and UI | `make check` passed with warnings denied. The workspace suite passed 284 tests, including a vote submitted while a checkpoint was being finalized. Two additional installed-CLI tests for archive round trips and the control center passed separately. TypeScript, ESLint and all 211 Vitest cases passed. |
| Browser | 81 offline Chrome cases passed across screen shapes and light and dark themes. Three additional installed-CLI cases passed against loopback services, including [real team controls](../web/e2e-native/teams.spec.ts), the 1,000-role picker, call timeline, source approval, independent task ratings and reload. The native suite ran again after the final server-only changes. |
| Native integration | [20 team scenarios](../scripts/team-smoke.mjs) used the installed Codex CLI with loopback Responses and a synthetic Antigravity CLI. A multi-part request planned as one assignment produced two parallel owners and a reviewer from three different families, one native turn and a separate verification assignment. A different case ran five tasks concurrently. A mixed-Unicode report above 200 KiB reached peer review, the workspace and synthesis with its final marker, and matched restored history byte for byte. |
| Failure behavior | Checked inability, missing trust, withheld answers, custom provider, loss of Neon with and without explicit fallback, peer consultation, repeated models at two efforts, cancellation, denied commands, failed review, role limits and review objections. The native driver also created and rewound an actual disposable file. |
| Memory | Fake CLI input capture checked both account boundaries during grant and revocation, including a delayed start. Tests covered scope changes, stale writes, dependency changes, expiry, source preview and an incomplete file mention at the byte limit. |
| Upgrade | A temporary copy of 0.3.1 build `6aad50584cee` saved a login and a pinned folder. Replacing it with the new CLI preserved both. A second restart preserved the approved note, a source edit made it stale and withdrawing trust blocked access. Local code signature verification and `node scripts/lifecycle.mjs --signed` passed. |

The separate [updater test](../scripts/update-fixture.sh) passed with disposable keys and releases. An open terminal delayed activation. A mismatched release failed its startup check, restored the previous data and was quarantined. Selected [test output](TEST-OUTPUT.md) excludes host details, private inputs and session identifiers.

The production model services were not benchmarked. These tests do not establish accuracy rankings, real concurrency limits, provider cost, a long-running load test or the behavior of an in-place update during a live conversation. A 1,000-role directory represents available specialties.

### Operational recovery

For a new chat, leave team mode disabled or select **Use solo** to stop further delegation. For a service rollback, first let active writes finish or cancel them and reconcile their actual effects. Preserve the app data directory and native history. Use the [managed recovery procedure](UPDATES.md) for an installed release. New records use additive fields and separate local keys. Older builds may skip reports with new states and do not understand memory grants. Returning to the newer build with the same profile restores access. Never resubmit an interrupted change without checking it first.

## 0.3.1 Claude specialists through Antigravity

Checked on December 22, 2026 on Apple silicon with Codex CLI 0.179.0 and Antigravity CLI 1.6.2. The [project bundle and CLI](SHA256SUMS) served web build `6aad50584cee` in isolated profiles. The live service remained on 0.2.0 throughout testing.

| Check | Observed result |
|---|---|
| Signed-in accounts | On the same Mac, 0.3.0 exposed 9 GPT and 17 Gemini choices. The signed 0.3.1 app retained those and added all six listed Claude choices. Both Opus 5.5 and Sonnet 5.5 had Low, Medium and High variants. The two Antigravity quota groups each supplied separate five-hour and weekly readings. |
| CLI startup | The installed Google CLI confirmed `claude-opus-5-5-high` and `claude-sonnet-5-5-medium` in restricted mode before input. Both exited cleanly after zero prompt bytes. Only the two empty test conversations were cleaned up. |
| Mixed teams | The [loopback test](../scripts/team-smoke.mjs) recorded the actual CLI used for each simulated answer. Astra assigned Sonnet to coding and Opus to review. Neon used a pinned GPT specialist and Sonnet in parallel, then Opus received both reports. The lead received all three reports and the workspace reply. The Opus vote carried into later routing. |
| Boundaries | Automated checks rejected an unsupported Claude family, an unavailable pin, mismatched startup model, and a Neon automatic plan missing a GPT specialist. A manual Claude-only roster worked under Neon. Missing or depleted Claude quota stayed separate from Gemini. |
| Upgrade | A disposable copy of the installed 0.2.0 executable started a solo chat. The signed 0.3.1 build opened the same test profile, retained the login, workspace trust and original answer ID, then continued that chat with Neon, GPT, Sonnet and Opus. After another restart, Astra saw the prior handoff and rating. The earlier workspace turns ran once each. The private update feed was untouched. |
| Browser | 81 Chrome cases and 2 installed-Codex loopback cases passed. Interactive checks covered [all six Claude variants](previews/agent-team-claude.png), the six-agent limit, lead promotion, [selected models](previews/agent-team-neon.png), reload, the [phone report](previews/agent-team-mixed.png) and feedback. The phone viewport was 390 × 844. |
| Package | 245 Rust tests, both optional installed-CLI tests, the native driver and 194 web tests passed. Formatting, strict Clippy, type checking, lint, the optimized web export, release build, signatures, checksums and both isolated lifecycle checks passed. |

Account discovery and the two Claude startup checks used the installed CLIs with existing sign-ins. Team answers used local test responses. Hosted generation, answer quality and exact quota consumption remain unverified. No release was published or live service restarted.

## 0.3.0 agent teams

Checked on December 22, 2026 on an Apple silicon Mac with Codex CLI 0.179.0 and Antigravity CLI 1.6.2. Both local executables served web build `afaac490b5f6` in separate temporary profiles. See the [team guide](AGENT-TEAMS.md) and [test harness](../scripts/team-smoke.mjs).

| Check | Observed result |
|---|---|
| Account discovery | The locally signed app found 9 GPT models, 17 Gemini variants and two Gemini usage windows through the installed CLIs. Both requested lead IDs were present. All nine GPT models started isolated ephemeral threads with matching model IDs and no transcript paths. No turns were submitted. Antigravity also confirmed the selected model and restricted permission mode during a no-prompt startup check. |
| Lead switching | The installed Codex CLI used local Responses. A stand-in CLI supplied Antigravity events. Request logs showed Astra planning and reviewing with Gemini as a specialist, then Neon planning and reviewing with GPT as a specialist. The previous team handoff reached the new planner and final reviewer after resume. |
| Parallel work | A barrier held three Gemini workers until five independent requests started. The sixth specialist received all five reports. The workspace and final lead received all six. Oversized Unicode reports were shortened with a visible marker and no broken characters. |
| Scope and permissions | An untrusted project was rejected. Withdrawing trust during delegation blocked the workspace turn and a subsequent request. Explicit file selection handled a quoted name with spaces. The Codex worker wrote a disposable file. Denying a separate command left its target absent. View-only clients could not start team work or change ratings. |
| Continuity and failure | Stop during delegation prevented submission. Stop during review preserved the workspace answer. A failed specialist, invalid final review, queued lead switch, cancellation, solo follow-up, reload, exact turn matching, Markdown export and rating changes were checked. Aggregate feedback reached later eligible plans. |
| Browser | 81 Chrome cases passed with offline fixtures across desktop, phone and other screen shapes. Both installed-Codex loopback cases passed. Additional interactive checks covered the [picker](previews/agent-team.png), [manual swap](previews/agent-team-neon.png), [six reports](previews/agent-team-six.png) and [phone feedback](previews/agent-report-phone.png). In a new team the local Responses endpoint saw `xhigh` on all three Astra calls for planning, execution and review. |
| Engineering | 244 workspace Rust tests passed. Both opt-in installed-CLI Rust tests also passed, as did the native driver, formatting, strict Clippy, TypeScript, lint and 190 web tests. The optimized web build exported nine pages. |
| Local package | Strict signature verification passed. The Finder bundle and standalone CLI passed isolated login, one-time link replay rejection, CSRF, workspace retention, replacement and shutdown checks. Disposable update builds tested upgrade, active-terminal deferral, persistence and rollback with a throwaway signing identity. |

The model responses and timing in the team previews are synthetic. The checks establish dispatch, permissions and state handling. They do not establish the quality of hosted answers, verify every model’s entitlement, or prove that a real Antigravity run will honor every restriction. No hosted generation, private update publication or live service restart was part of these checks.

## 0.2.0 automatic updates

The signed Finder launcher and standalone CLI both served build `3c020451088d` in isolated homes. Both passed login, replay prevention, CSRF, workspace retention and restart checks. The updated backend passed 217 Rust tests, with two optional native tests skipped, and strict Clippy. TypeScript, lint and 179 web tests passed. Chrome passed three update cases and four usage bar regressions. The [installed controls](previews/exui-updates.png) used a disposable profile with the signed release manifest.

The [upgrade exercise](../scripts/update-lifecycle.mjs) ran two real release builds using a throwaway publisher identity. It rejected a malformed manifest, remembered the disabled switch across restart, found a release in manual mode without staging it, deferred activation while a terminal was open and preserved sign-in and workspace state across replacement. A signed candidate reporting the wrong version triggered rollback and quarantine. The initial managed release also passed cold startup. No public distribution host was used.

## Historical 0.1.0 verification

Checked on this Apple silicon Mac on December 19, 2026. The updated ExUI web build ID is `ced5c7013697`. Its source baseline is ClaudeUI `improvements` revision `3a25262dc32ad79e7021393d5e3f4e4dbe590388`. That is a source revision, distinct from the installed ClaudeUI web build ID.

## Usage bar

The signed executable served a temporary workspace on an OS-assigned port. Only the Codex CLI probe used the existing signed-in profile. In Chrome, the Board bar matched the account reading for the single weekly limit, including the remaining share, local forecast and scheduled reset. The next automatic read arrived with a newer timestamp and the estimate updated. These checks sent no model prompt.

Disposable fixtures exercised two windows, a forecast across midnight, an older HTTP response arriving after a WebSocket update, manual refresh, visibility changes, rollover and recovery. A separate offline check confirmed that an expired 100% reading disappears from both the bar and Control Center without granting an assumed new allowance. Forecasts use the [current-window average](PROTOCOL.md#plan-usage). Future consumption and the exact time of exhaustion cannot be verified in advance.

## Reasoning effort update

The [Astra menu](previews/astra-efforts.png) and [live session](previews/native-session.png) were captured using a temporary profile. The temporary profile is intentionally signed out.

- The existing local Codex profile listed nine visible models. Seven offered Ultra. Both Luna models stopped at Max. Astra 6.3 included Persistent. The existing profile’s default remained Extra high.
- The browser selected Astra 6.3 and Ultra, reloaded the conversation, changed it to Max, stopped the session, reloaded it and resumed with Ultra. The CLI’s own saved turn contexts recorded `ultra`, `max` and `ultra` respectively. A second browser check compared the menu to every visible model in the isolated CLI catalog. That catalog can differ from the signed-in profile.
- The model provider was a local fixture. Codex sent `xhigh` to that endpoint for Ultra on Astra 6.3 and Sol 6.2. See [reasoning effort](PROTOCOL.md#reasoning-effort) for the distinction between the Codex session setting and the provider request.
- The Control Center test saved Ultra in a temporary project and checked the file after a reload. Switching to Luna cleared the incompatible override. The agent editor saved Sol 6.2 with Ultra in its TOML file.

## What ran

| Check | Observed result |
|---|---|
| Rust formatting and Clippy | Passed for the workspace and all targets with warnings treated as errors |
| Rust workspace | 204 tests passed. Both opt-in CLI tests also passed separately. |
| Next.js production export | 9 static pages generated and bundled in the optimized executable |
| Frontend | TypeScript and ESLint passed. Vitest passed 175 tests across 25 files. |
| Chrome with offline fixtures | The full run passed 71 of 72 cases, including all usage checks and screen shapes. After the terminal fix, the targeted run passed the earlier failure, a new retry case and the usage and terminal regressions. |
| Chrome with installed Codex 0.179.0 | Both end-to-end scenarios passed, including model-specific effort controls, visible replies, duplicate prompts, reload, stop, resume, search, actual file creation and rewind, command denial and a corrective note |
| Native CLI driver | Passed creation, streaming, permission update, stop, resume, fork, real file creation, preview, reverse patch and command denial |
| Native management | Temporary configuration, rules and hook validation, MCP discovery and settings, and a local plugin marketplace lifecycle passed. Archive and unarchive passed for plain and compressed transcripts. |
| Application replacement | A disposable workspace retained its pin, trust state and device sign-in across same-build executable replacement. Replay of a one-time sign-in link and a missing CSRF token were rejected. |
| Mac application | Info.plist and strict local signature verification passed. Both the release executable and the signed bundle executable passed isolated lifecycle checks and returned the same build ID. |
| Local profile | During verification of the original build the CLI was signed in and a read-only database check found 162 unique primary conversations, 140 compressed and 12 archived. Those two subsets can overlap. |
| Existing installation | The original check found ClaudeUI on port 7600 with build `c973eef9593a`. The ExUI updates leave that installation alone. |

Across these runs, 456 distinct cases passed, counting 204 ordinary Rust tests, two opt-in Rust tests, 175 Vitest checks and 75 browser scenarios once each. After the terminal correction, only the affected browser scenarios and usage bar checks were rerun. The driver and lifecycle checks are additional. See [selected local test output](TEST-OUTPUT.md).

## Running instance

The previous self-update verified build `cbd30c88560d` on port 7700. This build was packaged while that instance hosted the update conversation. The one-time restart helper waits for the same turn to finish successfully, checks for other work, verifies the bundle and checks the new server build after startup. The optional `--show` path passed a simulated restart test. The latest local result is in `target/restart-status.txt`. For a manual restart after closing live sessions and terminals, use [Restart ExUI.command](../Restart%20ExUI.command).

## Regression checks

- A terminal could be restored from an old session reading immediately after a successful close. The recorded trace showed HTTP 204, a new response with no terminal, then an attempt to reopen the closed socket. Two targeted tests reproduced the stale terminal and silent close failure on the earlier package. The updated version excludes the closed terminal from the cache and reports failed close requests without detaching. The tests delay the next session refresh and check retrying and reopening.

- Earlier runs exposed an upward scroll being overridden by a growing answer, a delayed send acknowledgement clearing newer draft text, and test timing issues. The final run passed the scroll thresholds and verified that a delayed acknowledgement preserves a new draft. The keyboard checks wait for focus on the actual message row. The finished-conversation check waits for each answer before submitting the next.
- The signed executable’s first readiness probe timed out on one earlier run. The lifecycle test now retries that read-only status check within the existing startup deadline. Both lifecycle runs reported `ced5c7013697`.


- Resuming a conversation preserves its original title. Repeated identical prompts and replies retain separate turns. A file ending in a newline now shows matching line totals in the transcript and Changes panel.
- The streaming transcript follows the growing list and footer. The browser test samples the distance to the end for 2.5 seconds, with a ten-pixel limit. After scrolling up, it checks the view stays within two pixels while streaming continues.
- Archived threads stay out of the active sidebar. Expired settings changes block pending sends. A View-only denial cannot transmit plan feedback or switch to a writable mode.
- Native rewind checks the exact preview and current files. Unit coverage includes sequential edits to a single file, later conflicting changes and invalid paths.
- Locked worktrees and live terminal reservations block Keep. A staged cleanup failure with an unrelated file left that file intact, exposed Retry cleanup and preserved a later user edit on retry.

## Scope and remaining checks

The model provider in both native tests was a loopback Responses fixture. The installed Codex process performed the local operations. No paid prompt was sent. The broader browser suite uses a deterministic event fixture. The phone runs used Chrome device emulation. These results establish local readiness for the tested workflows.

Unverified environments include live hosted inference, third-party OAuth and production plugins, physical iPhone and Safari installation, Tailscale routing, delivery through external push services, launch at login, and upgrades from a different database version. The Mac app has a local ad hoc signature. It has no Developer ID signature or notarization. Remote CI was not run.

See [protocol differences](PROTOCOL.md) for file-rewind boundaries, MCP verification, usage reporting and other differences from Claude-specific functionality. Use the [build targets](../README.md#storage-and-development) to repeat the checks. The extra `node scripts/lifecycle.mjs --bundle` check needs the default port free. Run `node scripts/lifecycle.mjs` or `node scripts/lifecycle.mjs --signed` while an ExUI instance is active.
