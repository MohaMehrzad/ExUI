# ExUI architecture

ExUI uses the ClaudeUI improvements branch at `3a25262dc32ad79e7021393d5e3f4e4dbe590388` as its UI and session-management baseline. The original directory names, Cargo package names and some internal event fields are retained for compatibility with its test corpus. Sessions use Codex or Antigravity.

## Two Mac clients, one Rust service

**ExUI.app** opens the browser client. [**ExUI Native.app**](../macos/README.md) renders a SwiftUI window with AppKit and Apple Liquid Glass on macOS 26 or later. It bundles the same Rust CLI and calls `exui open --print` to start or find the service. The Swift client exchanges the one-time token over loopback, keeps its own login in memory and uses authenticated HTTP and WebSocket connections. The server owns the sessions, permissions and database.

Quitting the native app normally revokes its login. Other clients and active work can continue. See [native design](../macos/Design.md) and [connection code](../macos/Core/Backend.swift).

## Runtime

1. The Finder launcher and `exui open` locate the server through a private control socket. If necessary, the executable starts a detached `serve` process. A directory lock permits one instance per data directory.
2. `crates/cui-server` serves the Next.js static export and authenticated HTTP and WebSocket routes on loopback. The API handles pairing, project trust, request validation and capabilities. A release requires a built static export.
3. `crates/cui-engine` obtains a fresh login-shell environment, pins the Codex home and passes the sanitized environment to child processes. Shell settings can be reloaded. The engine keeps the shell snapshot in memory.
4. `claude/manager.rs` owns the registry of live session actors. Each live chat has a dedicated session actor, event sequence, snapshot and bounded replay buffer. In dual-engine mode (`claude/codex/`), one session owns both a Codex `app-server` process and a lazy persistent native Antigravity `agy acp --stdio` peer (`claude/agy/`), synchronized via a persistent cross-engine continuity ledger (`claude/continuity.rs`). When Codex is absent (or when resuming an Antigravity-native session), `claude/agy/standalone.rs` drives `agy acp --stdio` directly and persists indexed JSONL transcripts in `<data_dir>/agy-sessions/`. A browser reconnects to the current epoch or resynchronizes using the snapshot and transcript.
5. `pty.rs` provides a real interactive Codex terminal, sign-in or shell. Session reservations prevent simultaneous chat and terminal ownership. A separate process holding a native thread writer lock is treated as an external owner. A terminal has its own replay buffer and exit notification.
6. `control/` uses short-lived or managed probes, CLI subprocesses and guarded file operations for configuration, MCP, agents, skills, plugins, hooks and account operations. Jobs report their progress separately from conversation events.

## Team turns

`claude/codex/teams.rs` attaches a team job to the session actor. Its prepare and review stages own the provider futures. Cancellation drops those jobs. Only the native Codex thread can perform workspace actions. A process-wide writer lease covers overlapping team roots from handoff until workspace completion. Approval, steering, rewind, terminal ownership and solo sessions keep their native paths.

`team/routing.rs` builds an eligible catalog, validates a structured plan and assigns stable task IDs. The scheduler in `team/dispatch.rs` runs independent tasks concurrently, passes complete accepted evidence along dependency edges and releases provider slots before a peer consultation. A different owner must review production evidence. Verifiers evaluating the workspace are selected outside its model family when permitted. A reviewer can challenge the proposal without receiving completion credit. Sparse user feedback informs routing but does not measure correctness. See the [team guide](AGENT-TEAMS.md).

`team/memory/` stores separately approved project records. Scope and revision checks protect edits and provider dispatch. Records come from the authenticated operator. Team messages cannot write durable knowledge. Per-turn context and structured reports remain distinct from project records. The private Codex notebook is outside this system.

## Storage

The engine scans the Codex sessions and archived_sessions directories, including compressed JSONL. It watches for changes and maintains a rebuildable SQLite search index. Primary conversations populate the main list. Subagent records can contribute to the session panel. Transcripts are written by Codex. Archiving affects the underlying Codex thread. Moving a conversation to Trash affects its local transcript.

The application database holds workspaces, trust choices, device state, audit records, local session metadata, token usage, rewind patches, team reports with per-call metadata, ratings and approved project notes. The in-flight marker contains a timestamp. It prevents automatic reuse of a prior brief across an uncertain workspace submission. A partial result is saved before the final review. An interrupted writer is never automatically replayed. Keep this directory private. The index and database can contain sensitive conversation text and file contents.

## Applying changes

A rewind is tied to a session, prompt and sequence of recorded patches. The server checks the preview token, paths, symlinks and current file contents before reversing the patch. Shell commands and arbitrary external effects cannot be recovered from file diffs.

Parallel attempts use independent worktrees based on HEAD. Keep checks for busy sessions, live terminals, locked worktrees and conflicting edits. It records the in-progress state before applying changes and the selected attempt before cleanup. A cleanup retry leaves the original checkout alone. If a crash makes the apply result uncertain, inspect the checkout manually before removing the remaining worktrees.
