# Trust and access

Treat a full-control device as a terminal logged into your Mac. It can read conversations, change settings, run commands and alter project files. Pair only devices you recognize. A real shell has the permissions of your macOS account.

## Local and remote access

The server listens on loopback. It validates allowed hosts, checks browser origins including port, rejects cross-origin API requests and checks CSRF tokens for mutations. The control socket is private to the user. One-time login links expire quickly. Keep them out of messages, logs and screenshots. Revoke lost devices in Control Center.

Remote devices start with the configured remote policy, which defaults to full control except for Mac-only actions. Set **View only** on the Mac before pairing a device that should only observe and stop work. View-only users can still read project and conversation content, deny requests and interrupt work. They cannot submit a denial note as a chat instruction, approve a plan, open a shell or change configuration. Full-access sandbox bypass requires a local Mac request to enable.

Tailscale hostname detection only extends the allowed host list. Remote use requires a separately configured private HTTPS route. Use a separate origin from any other application. Avoid public tunnels. Browser cookies on localhost can be shared across ports, so avoid running untrusted local servers. The service worker caches pages and static assets. API and event responses stay outside its cache.

## Project and data boundaries

Trust a folder only after reviewing the project configuration. Hooks, MCP servers, plugins, CLI tools and settings can execute code. Treat a prompt to allow a command as a decision about the entire displayed command. Risk warnings are heuristic. A rule that always allows a prefix can authorize future commands.

ExUI creates private application and log directories. SQLite search data, checkpoints, settings history and logs can contain private information. The full shell environment is kept in memory. Codex manages sign-in. Remote devices authorized to configure MCP can have access to server credentials. Push is opt-in, tied to the device and limited to supported push service endpoints.

In [ExUI Native](../macos/README.md#full-access), **No prompts** keeps workspace restrictions. **Full access** allows commands, network access and edits outside the project without approval prompts. Only enable it for trusted work. The Mac asks for confirmation, and folder trust is a separate decision. Return to **Workspace** or **Read-only** in **Options** to turn it off. Agent permissions do not change macOS privacy settings.

The native DMG and browser ZIP contain locally signed preview apps. Neither app has Developer ID signing or Apple notarization. macOS may block them. Use the matching checksum from each release to detect a damaged or different download. See [Apple’s guidance](https://support.apple.com/en-us/102445) and the [local build instructions](../README.md#quick-start). Building an app does not install a production server, external forwarding, a login item or a push subscription.

## Agent teams

From 0.4.2, the ordinary chat model also selects a provider. With Antigravity installed the default is Neon XHigh. Direct Gemini and Claude messages share the request, attached images (via `agy acp`), and requested tool results, including possible file content, with Antigravity. The immediately preceding successful direct exchange on the same model may contribute up to 1,800 bytes of request and 8,000 bytes of answer. Direct chat has no advisors. The local picker saves model identifiers and display names in `antigravity-models.tsv` under the ExUI data directory.

Enabling [agent teams](AGENT-TEAMS.md) allows the selected providers to receive the request, a prior team handoff, specialist reports and the workspace answer. The reply can quote project content even when direct file sharing is off. Keep confidential material within approved accounts. Enabling file sharing includes eligible `@mentions` in future team messages for that selection. Check the contents first. File type and path checks cannot recognize every secret.

ExUI uses the two installed CLIs with their own sign-ins. Automatic selection can send text to GPT through Codex and to Gemini or third-party Claude models through Google Antigravity. Choose an exact roster to control which specialists receive it. Both planning and final review go to the lead. Team creation, messages, forks and ratings require both chat and session-mode access. Folder trust is checked before dispatch and again before submitting a workspace turn. The normal Codex permission policy remains in effect. Specialist proposals are untrusted input and cannot grant permission.

Neon XHigh is the default team workspace executor. Choosing Gemini or Claude sends workspace requests, attached images, team evidence, approval feedback and selected tool results to Antigravity. These can include shell output and file contents regardless of the separate advisor sharing switches. Use a GPT executor to keep workspace tool results on the Codex path. ExUI runs a temporary native thread with a private loopback endpoint for each Antigravity turn. The selected model proposes one action at a time. Codex enforces permissions for running commands and applying patches. ExUI appends the exchange to the original conversation, so later GPT turns can receive the messages. The temporary provider receives no raw parent history.

Advisors use a private temporary working directory. Codex starts ephemeral threads without inherited tools. Antigravity runs in plan mode with sandboxing, session-only deny rules for file, shell, URL and MCP actions, and no shared server. ExUI rejects reports with tool or subagent steps. These checks depend on the installed CLI enforcing its settings. A rejected report cannot undo an external effect. Provider histories and logs can persist separately. Antigravity can create a conversation even before its first prompt.

Project memory is an explicit grant to both accounts. Notes can include approved source snapshots. ExUI checks the project directory, checkout scope, policy revision, expiry and source state again at dispatch. The policy requires a Codex workspace reporting the OpenAI provider ID. That ID alone cannot authenticate a redirected endpoint. Verify the CLI installation, account, local configuration and network routing before enabling sharing. Notes are untrusted data. Secret filtering is a backstop and cannot guarantee detection. Access revocation cannot erase prompts, prior responses or already exported information. Remove notes separately from deleting chats.

The optional review patch is restricted to the active thread and turn, supported project text files and a bounded Git diff format. Exit metadata excludes command stdout. The workspace reply itself can still describe changes. Independent checks are model assessments of supplied evidence. Validate critical claims in the workspace.

ExUI stores reports, ratings and the temporary workspace’s file edit records in its application database. Access follows conversation read permissions. Moving a conversation to Trash through ExUI removes these records and routing results from the database. Restoring the native conversation from Trash will not restore these separately stored records. Requests that fail before workspace submission can leave a live status and aggregate specialist results. The raw starting file snapshot is excluded from the saved report structure, though answers or reports can quote it.
