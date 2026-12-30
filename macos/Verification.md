# Native verification

## Native chat in 0.1.2

The [native preview](https://github.com/MohaMehrzad/ExUI/releases/tag/native-v0.1.2) is **0.1.2 (build 5)** for Apple silicon with the existing **0.5.6** Rust service. The two Xcode captures below show the same example conversation at the end of the chat in a 1080 × 1890 window. The session names, code, test results and quota readings are synthetic.

| Previous native view | New native view |
| --- | --- |
| [![Separate tool cards push earlier prose above the viewport](Previews/TranscriptBefore.png)](Previews/TranscriptBefore.png) | [![Two compact activity summaries leave the question, answer and Swift code visible](Previews/Transcript.png)](Previews/Transcript.png) |

Thirteen recorded calls and thirteen results occupy two expandable summaries. The second shows one failure even when closed. [Open the failing command](Previews/TranscriptDetails.png) · [Inspect an edit](Previews/TranscriptEdit.png) · [Open the code viewer](Previews/CodeReader.png) · [Light appearance](Previews/TranscriptLight.png)

| Check | Observed result |
| --- | --- |
| Unit tests | 68 passed. Tests include reversed results, duplicate IDs, steering, a 1,000-call group, pending requests, saved decision fallbacks, interrupted Antigravity text segments, Unicode excerpts and partial code fences. |
| Mac interface | All nine Xcode flows passed. They covered the message queue, teams, rewind, project memory, Full access, saved chats, streaming, history and the workspace. The run produced 52 named window captures. |
| Motion | Frame inspection of the portrait test window caught tool details and sidebar items drawing over the next row. After clipping the reveals, the next row stayed clear. Closing an edit and its full input returned the `swift test` row to within two points of its original position. |
| Saved transcript | The window kept an edit under the pointer and preserved a closed folder across a sidebar toggle. The larger viewer was wider than the inline code and its Find bar opened. Copy excluded line numbers. A private pasteboard contained the preview first and all 77,419 characters after loading the full log. |
| Live transcript | A wrapping choice made during streaming survived the final record. Inspecting an action kept its location. A 200-line reply followed to the end, paused while reading earlier text and resumed after jumping. |
| Portrait replay | A separate Xcode run replayed the 13 calls and 13 results through the packaged Rust service using a temporary local provider. The live view produced the same two summaries as the saved chat. Dragging across two lines selected the Swift text and left the gutter clear. Pressing ⌘F in the viewer opened AppKit’s search field. |
| Long history | The compact window opened on message 180. Prepending 30 earlier messages kept the previous page boundary visible. A jump from the first prompt reached the final reply. A separate 27-command group exposed the failure at action 25 before expanding the full list. |
| Service | The Rust helper extracted from the DMG passed 142 integration assertions, including checks for team behavior, approval, Full access, rewind and comparison. The local Codex harness passed 24 checks with a credential-free loopback provider. A separate fixture passed 12 checks for errors and retries. |
| Installed app | Seven checks passed against the app in Applications. It joined an isolated service without creating a conversation. On a normal quit it revoked its own login, exited cleanly and left the other client connected. |

The package was built in an isolated source copy, mounted read-only and compared with the installed copy. It uses ad hoc signing. Both code signatures validated locally. Gatekeeper rejected the copied application. The new build has no Developer ID signature or notarization.

The macOS 27.2.1 runs used Xcode 27.3. They exercised synthetic sessions and local provider fixtures. No real provider account was used. VoiceOver and the system Reduce Motion setting were not exercised. The minimum supported macOS 26 release remains untested. During a reconnect, the server can provide only the current streaming segment until the saved answer arrives.

The SHA-256 digest of `ExUI-Native-0.1.2-arm64.dmg` is `9a639823e33687ebe9de8bfb94c65b67a2767cc794d586d2bd38683c7312c794`.

## Previous preview · 0.1.1

The [0.1.1 DMG](https://github.com/MohaMehrzad/ExUI/releases/tag/native-v0.1.1) contains **ExUI Native 0.1.1 (3)** and **ExUI 0.5.6**. It uses the same Rust sources as `e6f2824`. The host ran macOS 27.2.1 on Apple silicon, Xcode 27.3, Swift 6.4.4 in Swift 6 language mode, Cargo 1.92.0, Node 24.12.0 and pnpm 9.15.0.

### Disk image

The [packaging script](Scripts/package-dmg.sh) rebuilt the app from the staged sources with remapped build paths and the repository license. It verified the image checksum, mounted it read-only and checked the Applications shortcut. The copied app matched the build and passed strict signature checks for both executables. Both are arm64 with a macOS 26.0 minimum. The Rust helper reported 0.5.6.

Gatekeeper’s execution assessment (`spctl --assess --type execute`) rejected the copied app. The signatures are ad hoc. Developer ID signing, Apple notarization and opening a quarantined download on a separate Mac remain unverified. See [local build instructions](README.md#build-from-source).

The SHA-256 digest of `ExUI-Native-0.1.1-arm64.dmg` is `58d933dd4d3276a8416694b676c12ca592115c2bb96c0e22be5dba5400336cb2`.

### Resuming a new session

An early check failed when Rust indexed a transcript before its first complete row. A disposable provider with an 85 ms delay reproduced the missing folder twice. Both runs passed after the Swift client began rechecking missing folder metadata on a stopped session. It makes at most six reads with 2.5 seconds of total backoff. A different folder, missing final path or unexpected live process still blocks the resume. No message or branch request is replayed.

### Results

| Check | What was verified |
| --- | --- |
| Xcode unit tests | 48 passed. New tests cover local eligibility, single-use scope, folder changes, comparison count, navigation, wire options and the fallback when a running process exits. |
| Native UI | The permission flow exercised the build 2 Debug app with its own bundle ID, disposable Rust service and test provider. The five other recorded UI flows are from the 0.1.0 baseline. |
| Swift client ↔ original Rust | 142 assertions passed using the helper copied from the build 3 DMG. A second client verified new, active, resumed, branched and comparison sessions. Tests also exercised real HTTP, WebSocket, database, filesystem and Git operations in disposable projects. |
| Installed Codex CLI | 24 assertions passed. Codex 0.180.0 used ExUI’s local Responses harness. Switching the live branch to Full access and back preserved the same process and required no extra model turn. The harness received exactly three requests in order and the child resumed with reviewed read-only access. |
| Signed release app | All seven lifecycle assertions passed on installed build 2. The Release executable joined a temporary service already used by another client. Opening the window created no sessions. A normal Mac quit revoked its device and left the other client and service available. The lifecycle probe requires other copies to be closed. |
| Injected failure responses | Twelve checks passed with a separate loopback HTTP fixture. A delayed folder that matched was accepted. Missing and changed folders failed review. A live follow-up carried read-only fallback permissions and did not replay after HTTP 503. Redirect, memory and rewind checks also passed. |
| Packaging and integrity | Debug and Release built. Strict Swift concurrency checks, warnings as errors and Swift formatting passed. Both local signatures verified. Xcode copied the helper with the same Mach-O UUID as the locked Cargo build. The native executable links AppKit and SwiftUI. No WebKit or fixture provider is linked into that executable. The original Rust, web source and Finder launcher were unchanged. |

The numbers count different kinds of checks. Several intentionally cover the same boundary from different sides. The fixture provider is a test double. It is never a selectable preset packaged with the release app.

### Window and service checks

| Flow in [NativeFlow.swift](UITests/NativeFlow.swift) | Observable result |
| --- | --- |
| Full access | The [menu](Previews/PermissionMenu.png) included the fifth option. Escape cancelled the [confirmation](Previews/FullAccessConfirmation.png). Folder trust was separate. The app displayed the [active mode](Previews/FullAccessActive.png), switched back to Workspace, then enabled Full access again. The [branch](Previews/PermissionBranch.png) started with Read-only selected and required its own confirmation. Its first message confirmed the requested mode. A new draft retained its original default. |
| Compact queue | Cancelling the sixth entry removed its row and offered to restore the draft. Rust retained the pending question and the first five messages in order. |
| Team report | A partial report exposed its warning. The specialist’s Helpful vote survived closing and reopening the report. A second client confirmed the saved feedback. |
| Rewind | Cancelling preserved both files. Confirming removed only those files. A second client checked the saved conversation and the original project file. |
| Project memory | The preview alone left Approve disabled. Approving and saving added one local note. Reopening, cancelling a new edit and cancelling the sharing prompt preserved both disabled account switches. |
| Workspace | The run used the folder picker, trust cancellation and approval, role search through R1000, live chat, file suggestions, image preview and removal, structured questions, Git status, search, board and two comparison diffs. It cancelled the first confirmation, kept a reviewed result, then launched again in dark and solid modes. |

### Observable checks

- The server rejected an untrusted project before creating a session. A cancelled trust prompt preserved the draft. The original checkout and a second checkout had independent trust state.
- The worker received a real permission response and an interruption. A refused submission was recoverable without duplicating a send or overwriting a newer draft. Ten 5 MiB test images round-tripped over the real transport.
- Comparison tests created disposable Git worktrees. A same-length patch change invalidated the old preview. Keeping applied only the reviewed patch. Discard preserved existing outstanding changes.
- The rewind test created two files. A subsequent manual change blocked the entire operation. After fresh review the reverse patch removed the two new files while the original project file and saved conversation survived. Reusing the checkpoint failed.
- Memory tests kept notes local by default. They rejected changed source contents, stale revisions and the wrong project scope. Changing the approved file marked the note stale. Removing the note preserved the file. No team request ran while the isolated test enabled sharing.
- The Control Center test decoded 12 server-backed sections. The other sections use local state or the current connection. The native configuration browser still has gaps described in the [run guide](README.md#scope-and-limitations).

## Run the checks

Run these from the repository root on an Apple silicon Mac. Inspect the foreground window for the UI tests. They launch a separate test bundle, type into its controls, and open native dialogs. Keep the machine available to Xcode while those tests run. The Release check needs other copies of **ExUI Native** closed. The original ExUI server can stay active throughout.

```sh
macos/Scripts/build.sh
xcrun swift-format lint --strict --recursive macos/App macos/Checks macos/Core macos/Tests macos/UITests
app="target/native-app/ExUI Native.app"
xcodebuild -project macos/ExUIMac.xcodeproj -scheme ExUIMac \
  -configuration Debug -destination 'platform=macOS,arch=arm64' \
  -derivedDataPath target/native-xcode test
macos/Scripts/check.sh "$app"
python3 -B macos/Scripts/check-failures.py
macos/Scripts/check-codex.py "$app"
macos/Scripts/check-release.sh "$app"
macos/Scripts/ui-test.sh
```

The Codex check needs the CLI on PATH. The test first verifies the temporary configuration is credential-free and uses the loopback provider. Individual UI runs accept `permissions`, `queue`, `team`, `rewind`, `memory`, `transcript`, `live`, `history` or `workspace` as the last argument. The default runs all nine. The scripts use separate data directories, private control sockets, temporary projects and ephemeral ports. Cancelling the fixture runner was also exercised. Its private probe and server exited and its temporary home was removed.

XCTest records are available locally under `target/native-xcode/Logs/Test` and `target/native-ui/run.*/Test.xcresult`. Named window captures and their original manifests are exported into each UI run’s `screenshots` directory. These generated files are ignored by Git. The selected preview PNGs are unedited copies of app-window captures.

## Rendered interface

The reference column is the existing web gallery. The second column is the SwiftUI window on this Mac. Both were captured at 1440 × 900 for these comparisons. Click an image to open it full size. Example session names, dates, quota readings and provider responses belong to the fixtures.

| Original ExUI | Native macOS |
| --- | --- |
| [![Original home](../docs/previews/glass/home.png)](../docs/previews/glass/home.png) | [![Native home](Previews/Home.png)](Previews/Home.png) |
| [![Original board](../docs/previews/glass/board.png)](../docs/previews/glass/board.png) | [![Native board](Previews/PopulatedBoard.png)](Previews/PopulatedBoard.png) |
| [![Original appearance](../docs/previews/glass/appearance.png)](../docs/previews/glass/appearance.png) | [![Native appearance](Previews/Appearance.png)](Previews/Appearance.png) |
| [![Original team selection](../docs/previews/glass/team.png)](../docs/previews/glass/team.png) | [![Native team selection](Previews/Team.png)](Previews/Team.png) |

The native home preserves the central folder mark, title, action order and prompt width. Mac traffic lights shift the sidebar top edge. Glass, menu metrics, typography rasterization and system sheet placement vary with macOS. The board keeps the same four groups. Bulk selection and some browser administration controls are outside this first build.

### Other native windows

[Conversation and code](Previews/Conversation.png) · [Two Git attempts](Previews/Compare.png) · [Review a rewind](Previews/Rewind.png) · [Specialist feedback](Previews/Specialist.png) · [Project memory](Previews/ProjectMemory.png) · [Compact queue after cancellation](Previews/QueueAfterCancel.png) · [Dark home](Previews/Dark.png)

The original [comparison](../docs/previews/glass/compare.png) uses 1280 × 640. The native comparison was captured at 1440 × 900. The compact queue and dark home use 900 × 620. The team report screenshot shows an intentionally partial result from a fixture that withholds change evidence.

## Coverage limits

The normal Rust service was already using the default port. The tested launches attached to isolated running services. A first launch with no existing worker on the default port remains untested. The active user service was left running. No private conversations or paid provider calls were needed. The tests establish local client and server integration. Live provider behavior remains unverified.

There was no test on a separate macOS 26 machine, Intel build, VoiceOver walkthrough, Gatekeeper download test or notarization. The deployment target was verified in both binaries. macOS controls provide accessibility semantics and the UI suite locates the controls by their labels and test identifiers. That is partial accessibility evidence.

Full access and rewind recheck the process before applying. Rust’s control endpoint has no atomic process-epoch precondition, so a process replacement in the final network interval remains possible. If a write is unconfirmed, inspect the current state before requesting another change. No unrestricted commands were run against personal projects or external providers.
