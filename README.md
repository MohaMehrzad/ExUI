# ExUI

A Mac workspace for Codex with optional Google Antigravity agent teams. The Finder launcher and command line executable both include the web app. Node and Rust are only needed to rebuild it.

## Quick start

Prerequisites: macOS (Apple silicon), Rust 1.92+, Node 22+, pnpm 9.15+, the Codex CLI (`codex`), and optionally the Google Antigravity CLI (`agy`).

```bash
git clone https://github.com/MohaMehrzad/ExUI.git
cd ExUI
make bundle
open ExUI.app
```

Alternatively run `./target/release/exui open` to start the local server on port 7700 and open a one-time sign-in link in your default browser. To use a standalone window, open the site in Safari and choose **File → Add to Dock**. If a new browser or installed web app shows a pairing code, approve that code from the Mac.

The launcher is ad hoc signed for local use on Apple silicon. It leaves login items and network forwarding alone.

## First session

1. Choose a project folder you trust. Check the displayed project path before you enable trust. Local configuration, tools, hooks and MCP servers can run programs on your Mac.
2. In 0.4.6, open **Model** beside the permission mode in an ordinary chat. With Antigravity installed, **Neon XHigh** is the default. Gemini and Claude use Antigravity and receive the request, attached images (via `agy acp`), and tool results. GPT uses Codex. Each provider can charge its own quota. See [direct chat](docs/AGENT-TEAMS.md#direct-chat).
3. Use **Board** to find ongoing work and pending approvals. Use **⌘K** to search messages and titles, **@** to mention a file and **/** for commands and skills. Press **?** for shortcuts.
4. Open the session panel to inspect edits, context, plans and tasks. **Rewind** previews supported file changes recorded during ExUI turns. Review the file list before applying it. It leaves the conversation intact.
5. Use **Control Center** for models, permissions, instructions, memory, skills, agents, hooks, MCP servers, plugins, marketplace, usage, account, devices, notifications and diagnostics. Project and user settings can affect other Codex clients.

**Reasoning effort** comes from the selected model in your installed Codex catalog. Pick **Effort → Ultra** in a new chat or change the effort between turns of an open conversation. Switching models resets the per-chat override. To save a default, use **Control Center → Model & behavior** and choose the intended scope. You can also specify a supported effort in the agent editor.

**Usage** stays at the top of each signed-in workspace. Each bar shows the share of the Codex allowance used and left. **Est. limit** gives the local day and time you would run out at the average pace for that window. **Resets first** means the next reset is expected to arrive sooner. Click a bar to see the scheduled reset, the last check and how the estimate was calculated. Use the refresh icon to check again. The number and duration of windows depend on your account.

[Usage details](docs/previews/usage-details.png) · [Usage on a phone](docs/previews/usage-phone.png) · [Effort menu for Astra 6.3](docs/previews/astra-efforts.png) · [Desktop](docs/previews/wide-light-home.png) · [Codex conversation](docs/previews/native-session.png) · [Command approval](docs/previews/native-approval.png) · [Phone layout](docs/previews/mobile-dark-permission.png) · [Control Center](docs/previews/tall-light-control.png)

## Agent teams

Team workspace actions default to **Neon XHigh**. Open **Executor** to pick any available direct Gemini, Claude or GPT model. The chat remembers the choice. **Use default** returns to Neon XHigh. For a difficult request, choose **GPT-6.3-Astra** at **Extra high** or above for one message. Automatic specialist selection excludes Astra 6.3. Lead, fallback and pinned specialist settings remain independent. GPT calls, including automatic GPT specialist calls, use Codex allowance.

Open **Agent team** beside the composer. A newly enabled team uses **Neon XHigh** to plan and review. Switch to **Astra 6.3 XHigh** at any time for future turns. Existing chats keep their choice. Pick **Automatic** for task-based routing or **Choose models** for an exact roster of up to six specialists. Under **Claude**, select the Opus and Sonnet efforts available on your Antigravity account. **Selected** shows all your picks across GPT, Gemini and Claude. The Codex workspace handles project tools and approvals. Click the lead to switch again or choose **Use solo**.

Sign in with both `codex` and `agy` on the Mac. Team requests can use both accounts’ quotas and share text between providers. Open **Role directory** for 100 or 1,000 specialties across ten departments. **Manage memory** lets you approve project decisions for the whole team. Both memory and direct file sharing start off. Review each contribution and rate its usefulness from **Team report**. See the [team guide](docs/AGENT-TEAMS.md), [setup preview](docs/previews/agent-team.png), [Claude choices](docs/previews/agent-team-claude.png) and [six-specialist report](docs/previews/agent-team-six.png). The previews use simulated responses.

If the installed server is already running, opening the local Finder bundle connects to that instance. Check **Control Center → Advanced → ExUI updates** for the running version. Agent teams require version 0.3.0 or later. Opus and Sonnet support starts in 0.3.1. The [call timeline](docs/previews/team-timeline.png), [directory](docs/previews/team-roles.png), independent checks and project memory require 0.4.0. Version 0.4.6 adds inline image attachments in Antigravity direct chat and team mode (via `agy acp`), persistent warm Antigravity workspace sessions, automatic ACP fallback, and `Changes requested` review findings.

## Automatic ExUI updates

On the Mac, open **Control Center → Advanced → ExUI updates** to see the running version, last check, release source and status. Automatic updates are on by default. **Check for updates** works even with the switch off. In that mode it only checks the manifest. The separate **Update Codex** button runs the Codex CLI updater.

ExUI checks signed releases at startup, hourly and when the local release manifest changes. It waits for ten quiet seconds after active chats, queued messages, approvals, background jobs and terminals finish. A successful update preserves your sign-in and workspace data. Use **Reload** when the window reports the new web build. A failed startup restores the previous release and app database. That version is then skipped.

This installation uses a private release folder on this Mac. Publishing a new signed ExUI version to the folder triggers discovery automatically. Local source edits and new Codex versions do not create an ExUI release. See the [update controls](docs/previews/exui-updates.png) and [release and recovery guide](docs/UPDATES.md).

## Commands

Run these from the project folder.

| Command | Purpose |
|---|---|
| `./target/release/exui open` | Start if necessary and open a signed-in browser |
| `./target/release/exui doctor` | Check the CLI, sign-in, shell environment, folder access and port |
| `./target/release/exui status` | Inspect the running server, chats and terminals |
| `./target/release/exui stop` | Shut down gracefully, allowing active turns up to 18 seconds |
| `./target/release/exui serve --port 7700` | Start in the foreground |
| `./target/release/exui codes` | List pending device requests |
| `./target/release/exui approve CODE` | Pair a device whose code you recognize |
| `./target/release/exui install-agent` | Optional. Copy this binary to Application Support and enable launch at login |
| `./target/release/exui uninstall-agent` | Remove the login item |

If opening fails, run `doctor` and check `~/Library/Logs/ExUI/background.log`. A port conflict requires stopping the conflicting service or choosing another port with `serve`. Once a server is running, `open` discovers its actual port via the private control socket. For a manual bundle replacement, finish your work and close terminals and live chat processes. You can use **Session actions → Stop process** for an idle chat. Double-click [Restart ExUI.command](Restart%20ExUI.command) to reopen the updated application. It checks for live chats and terminals before stopping the local server. A login item installed before 0.2.0 uses an older launcher. New launchers share the managed release folder.

## Working with Codex

- Indexed history includes local Codex CLI threads, compressed transcripts, archived conversations and search excerpts. A thread being written by another process stays read-only until that owner releases it. Use the terminal for interactive CLI-only actions.
- Edit an earlier message to fork before that turn, or resume the existing thread. You can queue follow-ups, cancel queued work, stop a turn, export Markdown, rename, pin and archive.
- To remove conversations across folders, click [**Select** beside **Search**](docs/previews/sidebar-selected.png) in the sidebar. Check the sessions, click **Delete** and review the titles and folders. **Move to Trash** moves their transcripts to the Mac’s Trash and removes their ExUI checkpoints. Your project files stay in place. Stop any active sessions or close their terminals before selecting them.
- **Try several ways** starts two to four Codex sessions in separate Git worktrees from HEAD. Each can use model quota. Your uncommitted edits stay in the original checkout. Compare the results, then keep one or discard the attempts. Keep applies uncommitted changes and checks for conflicts before writing. If cleanup pauses, release the lock or terminal and select **Retry cleanup**. If application was interrupted before the result was recorded, inspect your working tree first.
- The default workspace mode permits writing within the sandbox and lets Codex request extra access. Plan and read-only modes prohibit writes. Automatic workspace mode blocks escalations. Full access removes the sandbox and can be enabled only from the Mac. The interactive shell is a real terminal with your user permissions.
- For phone use, configure a private HTTPS route to the Mac's loopback port 7700 using a dedicated origin. Keep existing routes intact. Review remote permissions before pairing. Add to Home Screen on iPhone, open the installed app and approve its displayed code. Web Push is opt-in per device.

## Storage and development

ExUI keeps its own databases in `~/Library/Application Support/ExUI` and logs in `~/Library/Logs/ExUI`. Codex uses `$CODEX_HOME` or `~/.codex`. Override the CLI with an absolute `EXUI_CODEX_BIN` path. Testing can isolate data and logs with `EXUI_DATA_DIR` and `EXUI_LOG_DIR`.

Build on macOS with Rust 1.92+, Node 22+, pnpm, Git and the Apple command line tools. Chrome, the Codex CLI and Python 3 are used by the integration suites.

| Target | Effect |
|---|---|
| `make bundle` | Build the static site and locked Rust release, then sign a local Finder launcher |
| `make release` | Build the standalone executable |
| `make dev` | Serve the development UI through the Rust origin |
| `make check` and `make test` | Formatting, Clippy, Rust tests, typecheck, lint and Vitest |
| `make e2e` | Chrome desktop and emulated phone tests with offline fixtures |
| `make native` | Isolated Codex CLI tests with a local Responses provider and simulated Antigravity team turns |
| `make lifecycle` | Check authenticated state across same-release replacement in a temporary home |
| `make test-updates` | Exercise real upgrades and rollback with disposable releases, keys and data |
| `make publish-local` | Build a versioned release and sign it for automatic installation on this Mac |

See [verification and coverage](docs/VERIFICATION.md), [architecture](docs/ARCHITECTURE.md), [protocol](docs/PROTOCOL.md) and [security](docs/SECURITY.md).

## License

Licensed under the **MIT + NO CLAUDE License (MITNC-1.0)** (`LicenseRef-MITNC-1.0`). See [LICENSE](LICENSE) for full terms.
