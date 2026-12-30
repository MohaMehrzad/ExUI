<div align="center">

<img src="web/public/icon-192.png" alt="ExUI icon" width="76" height="76" />

# ExUI for Mac

**One bug. Two fixes. You pick.**

Ask Codex once. Compare two patches and keep the one you prefer. Work in a native Mac window with Apple Liquid Glass or in your browser. Both clients use the same local Rust service and also work with Google Antigravity.

**[Download ExUI Native 0.1.2 · DMG](https://github.com/MohaMehrzad/ExUI/releases/download/native-v0.1.2/ExUI-Native-0.1.2-arm64.dmg)** · [Installation and checksum](#exui-native-012) · [Browser edition](#exui-056) · [Try the interactive sample](https://mohamehrzad.github.io/ExUI/)

<sub>Native preview for Apple silicon and macOS 26 or later. Gatekeeper rejected this ad hoc signed build on the test Mac. [Build in Xcode](macos/README.md#build-from-source)</sub>

[![Try the cart example in your browser. Which fix would you keep?](docs/previews/glass/compare.png)](https://mohamehrzad.github.io/ExUI/)

<sub>The sample and [22-second demo](https://mohamehrzad.github.io/ExUI/ExUI-22s.mp4) use simulated replies. Try the sample without an account, a download or access to your files.</sub>

[![CI](https://github.com/MohaMehrzad/ExUI/actions/workflows/ci.yml/badge.svg)](https://github.com/MohaMehrzad/ExUI/actions/workflows/ci.yml) [![Latest Release](https://img.shields.io/github/v/release/MohaMehrzad/ExUI?display_name=tag)](https://github.com/MohaMehrzad/ExUI/releases/latest) [![Platform](https://img.shields.io/badge/platform-macOS%20Apple%20Silicon-1b1b19?logo=apple&logoColor=white)](#quick-start) [![Rust](https://img.shields.io/badge/rust-1.92%2B-orange?logo=rust&logoColor=white)](#development--architecture) [![Next.js](https://img.shields.io/badge/next.js-16-000000?logo=next.js&logoColor=white)](#development--architecture) [![License: MITNC-1.0](https://img.shields.io/badge/license-MITNC--1.0-blue)](LICENSE)

[Quick Start](#quick-start) · [Features](#features) · [Agent Teams](#how-agent-teams-work) · [Screenshots](#screenshots) · [CLI](#cli-commands) · [Development](#development--architecture) · [Join the pilot](https://github.com/MohaMehrzad/ExUI/discussions/1)

</div>

## Quick Start

### Check your Mac

You need an **Apple silicon Mac** and at least one of these tools installed and signed in.

- **[Codex CLI](https://github.com/openai/codex)** for GPT and the comparison below. Sign in with `codex login`. The comparison also needs Git.
- **Google Antigravity CLI** for Gemini and Claude. Sign in with `agy login`.

Either works on its own. Install both to switch between providers in a conversation. Your providers can receive prompts, code and tool output. Review [data access and permissions](docs/SECURITY.md) before using a private project.

### ExUI Native 0.1.2

**Apple silicon · macOS 26+ · SwiftUI and Apple Liquid Glass**

[Download the DMG](https://github.com/MohaMehrzad/ExUI/releases/download/native-v0.1.2/ExUI-Native-0.1.2-arm64.dmg) · [SHA256SUMS.txt](https://github.com/MohaMehrzad/ExUI/releases/download/native-v0.1.2/SHA256SUMS.txt) · [Release notes](https://github.com/MohaMehrzad/ExUI/releases/tag/native-v0.1.2)

1. Download both files into the same folder. In Terminal, run `shasum -a 256 -c SHA256SUMS.txt` there. Continue only if `ExUI-Native-0.1.2-arm64.dmg` reports `OK`.
2. Open the DMG, drag **ExUI Native.app** to **Applications**, eject the disk image and open **ExUI Native** from Applications. You can keep **ExUI.app** alongside it.
3. Choose a folder or reopen a saved conversation. **Options → Permissions** controls what the agent can do. [Full access](macos/README.md#full-access) requires a separate confirmation and allows edits outside the project.

This preview is ad hoc signed and has no Apple notarization. Gatekeeper rejected the app copied from the DMG on the test Mac. If macOS blocks it, [build from source in Xcode](macos/README.md#build-from-source) or [try the sample](https://mohamehrzad.github.io/ExUI/). A checksum verifies the downloaded file against this release. It does not establish publisher identity.

Native includes the ExUI 0.5.6 Rust service. Use **Help → Open ExUI in Browser** for integrated terminals, device administration and full settings. See the [native guide](macos/README.md) for shortcuts, screenshots and limitations.

### ExUI 0.5.6

**Version 0.5.6 was built locally from the tagged source. It has an ad hoc signature and has not been notarized by Apple.** macOS may block the download from opening. You can [try the browser sample](https://mohamehrzad.github.io/ExUI/) without changing any security settings.

1. Open the [browser edition release](https://github.com/MohaMehrzad/ExUI/releases/tag/v0.5.6) and read the signing notes. Download the ZIP ending in `macos-arm64.zip` and its own `SHA256SUMS.txt` into a separate folder.
2. In a folder containing those two files, run `shasum -a 256 -c SHA256SUMS.txt` in Terminal. Continue only if the ZIP reports `OK`. This checks the file against the published checksum.
3. Unzip the app and move **ExUI.app** into **Applications**. If an older copy is there, keep it until you have verified the new one. Open ExUI. If macOS blocks it, use the sample above or build the app yourself.
4. ExUI opens a one-time sign-in link in your default browser on port `7700`. Keep the link private. For a standalone window in Safari, choose **File → Add to Dock**.

<details>
<summary>Build from source instead</summary>

Use a fresh folder with Rust 1.92+, Node 22+, pnpm 9.15+, Git and the Apple Command Line Tools.

```bash
git clone https://github.com/MohaMehrzad/ExUI.git
cd ExUI
make bundle
open ExUI.app
```

</details>

### Compare two fixes

These steps show the browser controls. In [ExUI Native](macos/Previews/Compare.png), choose **Compare → 2 ways, side by side** in a new solo session.

1. Choose a trusted Git folder with a clean working tree. Use a disposable project for your first run. Turn off **Team** and choose a GPT model in **Model**.
2. Choose **Compare → 2 ways, side by side**. Describe one bug and send your prompt. Each attempt starts from the last commit in its own Git worktree. Uncommitted edits stay out of those copies. Both runs can use your provider quota.
3. Open **Show the diff** for each attempt. Choose **Keep this one** and confirm. The chosen change is applied to your working tree, ready to test and commit. You can also discard both.

[Recreate the cart example](https://mohamehrzad.github.io/ExUI/#mac) or [tell us when a second attempt would help](https://github.com/MohaMehrzad/ExUI/discussions/1). Replies on GitHub are public. Leave out private code and account details.

---

## Features

- **Native Codex & Antigravity engines with cross-model continuity** — Switch freely between Gemini, Claude (Opus 5.5 & Sonnet 5.5), and GPT inside one chat and project. Gemini and Claude run directly over a persistent `agy acp --stdio` session (real streaming, native tools, inline images, interactive approvals, live context usage, and instant `session/set_model` switching); switching between Codex (GPT) and Antigravity automatically syncs a bounded, secret-redacted continuity ledger (files changed, commands run, exit codes, and outcomes) so the next model picks up seamlessly. Works with both CLIs, Codex-only, or Antigravity-only.
- **Multi-model Agent Teams** — Coordinate up to 6 specialists across Gemini, GPT, and Claude in structured DAGs with a 1,000-role specialty directory, live call timeline, independent cross-family review (`Changes requested` findings), and native workspace execution on either Antigravity (`agy acp`) or Codex.
- **Single workspace writer, Changes & Rewind** — Sandboxing and interactive approvals stay in control across both engines. Preview and rewind supported file changes recorded on Codex or Antigravity turns without losing the conversation.
- **Opt-in Shared Project Memory** — Approve project decisions with anchored file digests, secret-guard filtering, expiry, and automatic staleness detection before sharing context across providers.
- **Try Several Ways** — Fork 2–4 parallel Codex sessions in isolated Git worktrees from `HEAD`, compare diffs side by side, and keep one or discard the rest.
- **Live Usage & Reset Forecasting** — Track 5-hour and weekly quota windows in the top bar with burn-rate exhaustion estimates and exact reset timestamps.
- **Control Center & Mobile Access** — Manage models, permissions, instructions, memory, skills, agents, hooks, MCP servers, plugins, marketplace, diagnostics, and paired remote devices over private HTTPS (e.g., Tailscale Serve) with opt-in Web Push.
- **Single self-contained binary** — The Rust server (`axum` + `rusqlite`) embeds the Next.js static export via `rust-embed`. No Node runtime is needed to run ExUI.

---

## How Agent Teams Work

Read-only specialists advise **one workspace executor**. The selected executor runs edits and commands under its native permission and approval settings.

```mermaid
flowchart LR
    U["User Request"] --> P["Lead Planner<br/>(Neon XHigh / Astra 6.3)"]
    P --> S["Parallel Specialists<br/>(Gemini · GPT · Claude · read-only)"]
    S --> R["Cross-Family Reviewer<br/>(Changes requested / Accepted)"]
    R --> W["Workspace Executor<br/>(Codex or Antigravity)"]
    W --> L["Lead Synthesis<br/>(Final Report & Timeline)"]
```

- **Orchestrator (Lead)**: Defaults to **Neon XHigh** for new teams. Switch between **Neon XHigh** and **Astra 6.3 XHigh** at any time for future turns.
- **Specialists**: Choose **Automatic** task-based routing (excludes Astra 6.3) or **Choose models** for an exact roster of up to 6 specialists across GPT, Gemini, and Claude. Specialists can receive the task, attached images, relevant team reports and opt-in context such as mentioned files or approved project notes. They have no workspace tools.
- **Workspace Executor**: Defaults to **Neon XHigh** and runs natively on `agy acp --stdio` (real token streaming, native file/command/MCP tools, interactive approvals, and unified diff capture for Changes & Rewind) or natively on Codex when a GPT executor is selected. Switch **Executor** to any direct Gemini, Claude, or GPT model per chat; for hard tasks, select **GPT-6.3-Astra** at **Extra high** or above.
- **Review & Accountability**: Cross-family reviewers verify producer deliverables and surface `Changes requested` findings alongside accepted reports without blocking the workspace when at least one producer succeeds. Every contribution appears in the **Team report** with call timeline metrics and optional usefulness ratings.

See [docs/AGENT-TEAMS.md](docs/AGENT-TEAMS.md) for quotas, data sharing boundaries, and configuration details.

---

## Screenshots

### Native Mac window

ExUI Native 0.1.2 adds [compact tool activity and a searchable code viewer](macos/README.md#reading-code-and-tool-activity). [Compare the same conversation before and after](macos/Verification.md#native-chat-in-012).

[![ExUI Native on macOS with the project chooser, sidebar and composer](macos/Previews/Home.png)](macos/Previews/Home.png)

| [Compare attempts](macos/Previews/Compare.png) | [Session permissions](macos/Previews/PermissionMenu.png) |
| --- | --- |
| ![Native comparison of two Git worktrees](macos/Previews/Compare.png) | ![Native permission menu with Full access](macos/Previews/PermissionMenu.png) |

[Native and browser windows side by side](macos/Verification.md#rendered-interface) · [Dark mode](macos/Previews/Dark.png) · [Conversation](macos/Previews/Transcript.png) · [Code viewer](macos/Previews/CodeReader.png) · [Team](macos/Previews/Team.png)

### Browser and mobile

![ExUI Home with Choose folder and three editable example tasks](docs/previews/glass/home.png)

<p align="center"><sub>These previews show the local 0.5.6 build with simulated responses.</sub></p>

| [Getting started](docs/previews/glass/guide.png) | [Board](docs/previews/glass/board.png) |
| --- | --- |
| ![Guide to folders, questions and file access](docs/previews/glass/guide.png) | ![Sessions grouped by status](docs/previews/glass/board.png) |
| [Agent team](docs/previews/glass/team.png) | [Appearance](docs/previews/glass/appearance.png) |
| ![Select the lead, specialists and sharing options](docs/previews/glass/team.png) | ![Theme, glass, spacing and code settings](docs/previews/glass/appearance.png) |

<p align="center">
  <img src="docs/previews/glass/mobile.png" width="30%" alt="Starting on a phone in light mode" />
  <img src="docs/previews/glass/mobile-dark.png" width="30%" alt="Returning to a recent project in dark mode" />
</p>

<details>
<summary>Earlier builds and test captures</summary>

[Team report](docs/previews/team-report.png) · [Multi-Model Agent Team Picker](docs/previews/agent-team-claude.png) · [1,000-Role Specialty Directory](docs/previews/team-roles.png) · [Live Quota and Reset Forecast](docs/previews/usage-details.png) · [Agent Team Call Timeline](docs/previews/team-timeline.png) · [Desktop Workspace](docs/previews/wide-light-home.png) · [Mobile Dark Mode Approvals](docs/previews/mobile-dark-permission.png)

[Codex session](docs/previews/native-session.png) · [Command approval](docs/previews/native-approval.png) · [Astra effort menu](docs/previews/astra-efforts.png) · [Control Center](docs/previews/tall-light-control.png) · [Bulk sidebar delete](docs/previews/sidebar-selected.png) · [Six-specialist report](docs/previews/agent-team-six.png) · [ExUI updates](docs/previews/exui-updates.png) · [Usage on phone](docs/previews/usage-phone.png)

</details>

---

## First Session

1. Click **Choose folder** and select a project on your Mac. Check the full path. Only trust folders you know because local hooks, tools and MCP servers can run programs.
2. Select **Explain the project** for a draft you can edit, or type your own question. For a first look without edits, choose **Read-only** in the permission menu. Open **Options** if you don’t see the menu.
3. Click the up arrow to send. If ExUI asks you to trust the folder, check the path again. For a solo session, choose **Trust and send** in the native app or **Trust and start** in the browser. Read any requested action before allowing it.
4. Reopen the conversation from **Sessions**. The **Board** shows which sessions need attention.

To change the model or work with a team, use the model picker or **Team** in the message box. Use **⌘K** to search and **@** to mention files. In ExUI Native, open **Help → Getting Started** or see the [Mac shortcuts](macos/README.md#first-session-and-shortcuts). In the browser, use **/** for commands and skills and **?** for keyboard shortcuts.

In the native app, press **⌘,** to customize Apple Liquid Glass in **Appearance**. In the browser, use **Control Center → Appearance** to choose a theme, code size, spacing and how [Liquid Glass UI](https://liquidglass.onemorethink.dev/) looks on this device. **Auto** uses a soft center with a clear rim and follows your device’s transparency setting. Choose **Liquid** for clearer glass, **Frosted** for more blur or **Solid** to turn glass off. You can click an option, drag the lens along a row or use the arrow keys.

The sidebar, usage meter, tools and message box float over one background. As you scroll, messages fade at the controls. The browser handles the blur. The [glass renderer](web/vendor/liquid-glass/README.md) samples only decorative artwork for refraction. It never receives your drafts, messages or files. The controls also work without WebGL2.

---

## CLI Commands

Run these using `./ExUI.app/Contents/MacOS/ExUI` (or `./target/release/exui` when built from source):

| Command | Purpose |
|---|---|
| `exui open` | Start the server if needed and open a signed-in browser |
| `exui doctor` | Check CLI availability, sign-in, shell environment, folder access, and port |
| `exui status` | Inspect the server, live chats, running terminals and background jobs |
| `exui stop` | Shut down gracefully, allowing active turns up to 18 seconds |
| `exui stop --if-idle` | Stop only when the server can verify that all work has finished and chats and terminals are closed |
| `exui serve --port 7700` | Run the server in the foreground |
| `exui codes` | List pending device pairing requests |
| `exui approve CODE` | Approve a pairing code displayed on another device |
| `exui install-agent` | Enable launch at login for the default profile after verifying the worker is idle |
| `exui uninstall-agent` | Remove the login item |

If opening fails, run `exui doctor` and inspect `~/Library/Logs/ExUI/background.log`. When replacing a local bundle manually, close live chats and terminals and run [Restart ExUI.command](Restart%20ExUI.command).

---

## Working with Codex & Remote Access

- **Indexed history** — Searches local Codex CLI threads, compressed transcripts, and archived conversations. Threads held open by another process remain read-only until released.
- **Bulk cleanup** — Click **Select** in the sidebar to move selected transcripts to the macOS Trash and remove their ExUI checkpoints while leaving project files intact.
- **Sandbox modes** — Workspace allows edits in the sandbox and prompts for escalations. Plan mode and Read-only prohibit writes. No prompts keeps workspace limits. Full access removes the sandbox and approval prompts and can only be enabled locally on the Mac.
- **Phone access** — Route a private HTTPS origin (for example, Tailscale Serve) to loopback port `7700`, open it on your phone, add it to Home Screen, and approve its pairing code from the Mac. Review remote permissions before pairing; Web Push is opt-in per device.
- **Updates** — Check [GitHub Releases](https://github.com/MohaMehrzad/ExUI/releases) for native previews and browser releases. Replace the native app manually. The Rust updater in the browser uses a private feed on the Mac. See [updates and recovery](docs/UPDATES.md).

---

<a name="storage-and-development"></a>

## Development & Architecture

ExUI stores its databases in `~/Library/Application Support/ExUI` and logs in `~/Library/Logs/ExUI`. Codex uses `$CODEX_HOME` or `~/.codex`. Override paths during development or testing with `EXUI_CODEX_BIN`, `EXUI_DATA_DIR`, and `EXUI_LOG_DIR`.

| Target | Effect |
|---|---|
| `macos/Scripts/build.sh` | Build the SwiftUI app and Rust helper with Xcode and Cargo |
| `macos/Scripts/package-dmg.sh` | Build and verify a native preview DMG and checksum in `target/native-dist/` |
| `make bundle` | Build the static web export, locked Rust release, and ad hoc signed `ExUI.app` |
| `make release` | Build the standalone executable (`target/release/exui`) |
| `make dev` | Run Next.js dev server proxied through the Rust backend on port `7700` |
| `make check` | `cargo fmt --all -- --check` and strict `cargo clippy -- -D warnings` |
| `make test` | Rust workspace tests plus web `typecheck`, `lint`, and Vitest |
| `make e2e` | Playwright desktop and mobile tests against offline `fake-claude` fixtures |
| `make native` | Isolated Codex CLI integration tests with loopback Responses and simulated Antigravity turns |
| `make lifecycle` | Verify login and workspace persistence across executable replacement |
| `make test-updates` | Exercise signed upgrades and automatic rollback with disposable keys |
| `make test-recovery` | Verify interrupted update recovery and history polling in disposable profiles |
| `make publish-local` | Build and sign a local release into the private update feed |

### Documentation

- [ExUI Native for Mac](macos/README.md) — Installation, shortcuts, permissions and Xcode setup
- [Native verification](macos/Verification.md) — Mac screenshots, tests and remaining gaps
- [Agent Teams Guide](docs/AGENT-TEAMS.md) — Direct chat, routing, quotas, memory, and limits
- [Architecture](docs/ARCHITECTURE.md) — Workspace crates, backend, and frontend design
- [Protocol Reference](docs/PROTOCOL.md) — Codex & Antigravity wire details and API surface
- [Security & Trust Model](docs/SECURITY.md) — Local/remote boundaries, sandboxing, and provider data sharing
- [Updates & Recovery](docs/UPDATES.md) — Signed release format, local publishing, and rollback
- [Verification Record](docs/VERIFICATION.md) — Local test coverage and release verification history
- [Contributing](CONTRIBUTING.md) · [Changelog](CHANGELOG.md)

---

## License

Licensed under the **MIT + NO CLAUDE License (MITNC-1.0)** (`LicenseRef-MITNC-1.0`). See [LICENSE](LICENSE) for full terms.
