<div align="center">

<img src="web/public/icon-192.png" alt="ExUI icon" width="76" height="76" />

# ExUI

**A native macOS web workspace for Codex and Google Antigravity — with native `agy acp`, seamless cross-model continuity, and multi-model Agent Teams (Gemini, GPT, Claude).**

[![CI](https://github.com/MohaMehrzad/ExUI/actions/workflows/ci.yml/badge.svg)](https://github.com/MohaMehrzad/ExUI/actions/workflows/ci.yml)
[![Latest Release](https://img.shields.io/github/v/release/MohaMehrzad/ExUI?display_name=tag)](https://github.com/MohaMehrzad/ExUI/releases/latest)
[![Platform](https://img.shields.io/badge/platform-macOS%20Apple%20Silicon-1b1b19?logo=apple&logoColor=white)](#quick-start)
[![Rust](https://img.shields.io/badge/rust-1.92%2B-orange?logo=rust&logoColor=white)](#development--architecture)
[![Next.js](https://img.shields.io/badge/next.js-16-000000?logo=next.js&logoColor=white)](#development--architecture)
[![License: MITNC-1.0](https://img.shields.io/badge/license-MITNC--1.0-blue)](LICENSE)

[Quick Start](#quick-start) · [Features](#features) · [Agent Teams](#how-agent-teams-work) · [Screenshots](#screenshots) · [CLI](#cli-commands) · [Development](#development--architecture) · [License](#license)

</div>

![ExUI Multi-Model Agent Team Report](docs/previews/team-report.png)

<p align="center"><sub>Previews use simulated responses. ExUI runs locally on your Mac with a single self-contained binary and embedded web UI.</sub></p>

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

ExUI runs a structured handoff pipeline where read-only specialists advise and **one workspace executor** performs real edits and shell commands under Codex permissions and approvals:

```mermaid
flowchart LR
    U["User Request"] --> P["Lead Planner<br/>(Neon XHigh / Astra 6.3)"]
    P --> S["Parallel Specialists<br/>(Gemini · GPT · Claude · read-only)"]
    S --> R["Cross-Family Reviewer<br/>(Changes requested / Accepted)"]
    R --> W["Workspace Executor<br/>(Codex Sandbox & Approvals)"]
    W --> L["Lead Synthesis<br/>(Final Report & Timeline)"]
```

- **Orchestrator (Lead)**: Defaults to **Neon XHigh** for new teams. Switch between **Neon XHigh** and **Astra 6.3 XHigh** at any time for future turns.
- **Specialists**: Choose **Automatic** task-based routing (excludes Astra 6.3) or **Choose models** for an exact roster of up to 6 specialists across GPT, Gemini, and Claude. Specialists receive supplied text only (plus opt-in `@mentioned` files or approved Project Memory notes) and never run tools directly.
- **Workspace Executor**: Defaults to **Neon XHigh** and runs natively on `agy acp --stdio` (real token streaming, native file/command/MCP tools, interactive approvals, and unified diff capture for Changes & Rewind) or natively on Codex when a GPT executor is selected. Switch **Executor** to any direct Gemini, Claude, or GPT model per chat; for hard tasks, select **GPT-6.3-Astra** at **Extra high** or above.
- **Review & Accountability**: Cross-family reviewers verify producer deliverables and surface `Changes requested` findings alongside accepted reports without blocking the workspace when at least one producer succeeds. Every contribution appears in the **Team report** with call timeline metrics and optional usefulness ratings.

See [docs/AGENT-TEAMS.md](docs/AGENT-TEAMS.md) for quotas, data sharing boundaries, and configuration details.

---

## Screenshots

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/previews/agent-team-claude.png" alt="Multi-Model Agent Team Picker" /><br />
      <sub><b>Multi-Model Agent Team Picker</b> — Pick GPT, Gemini, and Claude variants with live quota windows</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/previews/team-roles.png" alt="1,000-Role Specialty Directory" /><br />
      <sub><b>Role Directory</b> — 100 or 1,000 specialties across 10 departments</sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/previews/usage-details.png" alt="Live Quota and Reset Forecast" /><br />
      <sub><b>Usage & Reset Forecast</b> — Burn-rate exhaustion estimates for active quota windows</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/previews/team-timeline.png" alt="Agent Team Call Timeline" /><br />
      <sub><b>Call Timeline</b> — Per-call queue time, elapsed time, tokens, and output size</sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/previews/wide-light-home.png" alt="Desktop Workspace" /><br />
      <sub><b>Desktop Workspace</b> — Clean composer, Board, search (⌘K), and session sidebar</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/previews/mobile-dark-permission.png" alt="Mobile Dark Mode Approvals" /><br />
      <sub><b>Mobile Dark Mode</b> — Review and approve file writes and commands from your phone</sub>
    </td>
  </tr>
</table>

More previews: [Codex session](docs/previews/native-session.png) · [Command approval](docs/previews/native-approval.png) · [Astra effort menu](docs/previews/astra-efforts.png) · [Control Center](docs/previews/tall-light-control.png) · [Bulk sidebar delete](docs/previews/sidebar-selected.png) · [Six-specialist report](docs/previews/agent-team-six.png) · [ExUI updates](docs/previews/exui-updates.png) · [Usage on phone](docs/previews/usage-phone.png)

---

## Quick Start

### Prerequisites

- **macOS** on Apple Silicon
- At least one supported CLI signed in on your Mac:
  - **[Codex CLI](https://github.com/openai/codex)** (`codex login`) for GPT models and Codex features
  - **Google Antigravity CLI** (`agy login`) for native Gemini and Claude models
  - Install **both** for full dual-engine cross-model switching and 3-family Agent Teams (Gemini + GPT + Claude)

### Option 1 — Download from GitHub Releases

1. Download `ExUI-v0.5.0-macos-arm64.zip` from [GitHub Releases](https://github.com/MohaMehrzad/ExUI/releases/latest) (built cleanly on GitHub Actions with SHA-256 checksums in `SHA256SUMS.txt`).
2. Unzip `ExUI.app` and move it where you like (e.g., `/Applications`).
3. Because the launcher is ad hoc signed for local use, clear the macOS quarantine attribute on first launch:
   ```bash
   xattr -dr com.apple.quarantine ExUI.app
   open ExUI.app
   ```
4. ExUI starts the local server on port `7700` and opens a one-time sign-in link in your default browser. For a standalone window, open the site in Safari and choose **File → Add to Dock**.

### Option 2 — Build from Source

Requires **Rust 1.92+**, **Node 22+**, **pnpm 9.15+**, Git, and the Apple Command Line Tools:

```bash
git clone https://github.com/MohaMehrzad/ExUI.git
cd ExUI
make bundle
open ExUI.app
```

### First Session

1. Choose a project folder you trust. Review the displayed path before enabling trust — local hooks, tools, and MCP servers can execute programs on your Mac.
2. Open **Model** beside the permission mode to choose Gemini, Claude, or GPT.
3. Toggle **Agent team** to collaborate across models, or click **Board** to monitor ongoing turns and pending approvals.
4. Use **⌘K** to search messages and titles, **@** to mention files, **/** for commands and skills, and **?** for keyboard shortcuts.

---

## CLI Commands

Run these using `./ExUI.app/Contents/MacOS/ExUI` (or `./target/release/exui` when built from source):

| Command | Purpose |
|---|---|
| `exui open` | Start the server if needed and open a signed-in browser |
| `exui doctor` | Check CLI availability, sign-in, shell environment, folder access, and port |
| `exui status` | Inspect the running server, live chats, and open terminals |
| `exui stop` | Shut down gracefully, allowing active turns up to 18 seconds |
| `exui serve --port 7700` | Run the server in the foreground |
| `exui codes` | List pending device pairing requests |
| `exui approve CODE` | Approve a pairing code displayed on another device |
| `exui install-agent` | Optional: copy the binary to Application Support and enable launch at login |
| `exui uninstall-agent` | Remove the login item |

If opening fails, run `exui doctor` and inspect `~/Library/Logs/ExUI/background.log`. When replacing a local bundle manually, close live chats and terminals and run [Restart ExUI.command](Restart%20ExUI.command).

---

## Working with Codex & Remote Access

- **Indexed history** — Searches local Codex CLI threads, compressed transcripts, and archived conversations. Threads held open by another process remain read-only until released.
- **Bulk cleanup** — Click **Select** in the sidebar to move selected transcripts to the macOS Trash and remove their ExUI checkpoints while leaving project files intact.
- **Sandbox modes** — Workspace mode allows edits in the sandbox and prompts for escalations; Plan and Read-only prohibit writes; Automatic blocks escalations; Full access removes the sandbox (local Mac only).
- **Phone access** — Route a private HTTPS origin (for example, Tailscale Serve) to loopback port `7700`, open it on your phone, add it to Home Screen, and approve its pairing code from the Mac. Review remote permissions before pairing; Web Push is opt-in per device.
- **Automatic signed updates** — Manage updates under **Control Center → Advanced → ExUI updates**. ExUI verifies Ed25519 signatures, waits for ten quiet seconds with no active chats/jobs/terminals, snapshots `app.db`, and rolls back automatically if startup checks fail. See [docs/UPDATES.md](docs/UPDATES.md).

---

## Development & Architecture

ExUI stores its databases in `~/Library/Application Support/ExUI` and logs in `~/Library/Logs/ExUI`. Codex uses `$CODEX_HOME` or `~/.codex`. Override paths during development or testing with `EXUI_CODEX_BIN`, `EXUI_DATA_DIR`, and `EXUI_LOG_DIR`.

| Target | Effect |
|---|---|
| `make bundle` | Build the static web export, locked Rust release, and ad hoc signed `ExUI.app` |
| `make release` | Build the standalone executable (`target/release/exui`) |
| `make dev` | Run Next.js dev server proxied through the Rust backend on port `7700` |
| `make check` | `cargo fmt --all -- --check` and strict `cargo clippy -- -D warnings` |
| `make test` | Rust workspace tests plus web `typecheck`, `lint`, and Vitest |
| `make e2e` | Playwright desktop and mobile tests against offline `fake-claude` fixtures |
| `make native` | Isolated Codex CLI integration tests with loopback Responses and simulated Antigravity turns |
| `make lifecycle` | Verify login and workspace persistence across executable replacement |
| `make test-updates` | Exercise signed upgrades and automatic rollback with disposable keys |
| `make publish-local` | Build and sign a local release into the private update feed |

### Documentation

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
