"use client";

import { useQuery, useQueryClient } from "@tanstack/react-query";
import clsx from "clsx";
import {
  Archive,
  ArchiveRestore,
  Copy,
  FileDown,
  GitBranch,
  GitFork,
  MoreHorizontal,
  PanelBottom,
  PanelRight,
  Pencil,
  SquareTerminal,
  Square,
  TerminalSquare,
  Trash2,
  X,
} from "lucide-react";
import { useRouter, useSearchParams } from "next/navigation";
import { Suspense, useEffect, useMemo, useRef, useState } from "react";
import { GlassPanel } from "@/components/glass";
import { SessionWorkspace } from "@/components/layout/session-workspace";
import { AppShell } from "@/components/shell/app-shell";
import { useShortcut } from "@/components/shell/shortcuts";
import { ErrorBoundary } from "@/components/error-boundary";
import { HeaderSlot, usePageHeader } from "@/components/shell/header-slot";
import { Button, Dialog, IconButton, Menu, StatusDot, Tooltip } from "@/components/ui";
import { Transcript } from "@/features/chat/transcript";
import { createBranchEdits, TranscriptActionsContext } from "@/features/chat/transcript-actions";
import { Composer, SubmitCancelled } from "@/features/composer/composer";
import { TrustDialog } from "@/features/folders/folder-picker";
import { BypassDialog } from "@/features/session/bypass-dialog";
import { EffortPicker } from "@/features/session/effort-picker";
import { TeamPicker } from "@/features/session/agent-team";
import { TeamProgress } from "@/features/session/team-report";
import { changesModel, useComposerModel } from "@/lib/composer-model";
import { InputCards } from "@/features/session/input-cards";
import { SessionPanel } from "@/features/session/panel/session-panel";
import { ReadingMenu } from "@/features/session/reading-menu";
import { TerminalPanel } from "@/features/terminal/terminal-panel";
import { ApiError, api, qs, uncertainWrite } from "@/lib/api";
import { modelFor } from "@/lib/codex";
import { useModels } from "@/lib/control/queries";
import { basename, formatCost } from "@/lib/format";
import { useWorkspaces } from "@/lib/queries";
import { cancelQueued, dismiss, forgetDelivery, interrupt, isUntrustedFolder, sendMessage, setEffort, setMode, setModel, useSessionController } from "@/lib/session-controller";
import { useShapeLayout } from "@/lib/layout";
import { useScreenShape } from "@/lib/screen";
import { addOptimistic, emptySession, withNotice } from "@/lib/session-reducer";
import { useCopyValue } from "@/components/copy-value";
import { errorMessage } from "@/lib/toast";
import { signalFor } from "@/lib/signal";
import { markViewed, useApp, useCan, useSessionSettled, useSessions } from "@/lib/store";
import type { ExportedSession, GitStatus, ImageInput, PtyInfo, SessionDetail, StartedSession } from "@/lib/types";

function useDetail(id: string) {
  return useQuery({
    queryKey: ["session", id],
    queryFn: () => api.get<SessionDetail>(`/api/sessions/${id}`),
    refetchInterval: 15_000,
  });
}

function StateLabel({ state }: { state: string }) {
  const label =
    state === "running" ? "Working" : state === "awaiting_input" ? "Needs you" : state === "starting" ? "Starting" : state === "idle" ? "Live" : state === "stopping" ? "Stopping" : "";
  if (!label) return null;
  return (
    <span className="flex shrink-0 items-center gap-1.5 px-1.5 py-1 text-xs text-fg-muted max-sm:px-0">
      <StatusDot state={state as never} />
      <span className="max-sm:hidden">{label}</span>
    </span>
  );
}

function Title({ id, title, editing, setEditing }: { id: string; title: string; editing: boolean; setEditing(v: boolean): void }) {
  const [value, setValue] = useState(title);
  const qc = useQueryClient();
  useEffect(() => setValue(title), [title]);
  const save = async () => {
    setEditing(false);
    const t = value.trim();
    if (!t || t === title) return;
    useSessions.getState().update(id, (s) => ({ ...s, title: t }));
    try {
      await api.patch(`/api/sessions/${id}`, { title: t });
      qc.invalidateQueries({ queryKey: ["sessions"] });
    } catch (e) {
      useSessions.getState().update(id, (s) => withNotice({ ...s, title }, "error", errorMessage(e)));
    }
  };
  if (editing) {
    return (
      <input
        autoFocus
        value={value}
        onChange={(e) => setValue(e.target.value)}
        onBlur={save}
        onKeyDown={(e) => {
          if (e.key === "Enter") void save();
          if (e.key === "Escape") {
            setValue(title);
            setEditing(false);
          }
        }}
        aria-label="Session title"
        className="h-9 min-w-0 flex-1 rounded-control border border-accent bg-surface px-3 text-sm font-medium outline-none pointer-coarse:text-base"
      />
    );
  }
  return (
    <button type="button" onClick={() => setEditing(true)} className="min-h-9 min-w-0 truncate rounded-control px-1.5 text-left text-[.925rem] font-semibold tracking-[-.025em] hover:bg-hover pointer-coarse:min-h-11" title="Rename">
      {title}
    </button>
  );
}

function SessionView({ id }: { id: string }) {
  useSessionController(id);
  /** Failures of actions on this session show as a notice in the conversation. */
  const reportError = (e: unknown) => useSessions.getState().update(id, (st) => withNotice(st, "error", errorMessage(e)));
  const router = useRouter();
  const qc = useQueryClient();
  // Not re-rendered per streamed token: only the transcript shows the draft (and subscribes to it).
  const settled = useSessionSettled(id);
  const empty = useMemo(() => emptySession(id), [id]);
  const s = settled ?? empty;
  useEffect(() => markViewed(id), [id]);
  const live = useApp((st) => st.live[id]);
  const { data: detail } = useDetail(id);
  const cwd = detail?.summary?.cwd ?? detail?.snapshot?.cwd ?? null;
  const external = detail?.external ?? null;
  const [terminal, setTerminal] = useState<PtyInfo | null>(null);
  const closedTerminal = useRef<string | null>(null);
  // Hidden keeps the terminal's process running (and the session held by it).
  const [termHidden, setTermHidden] = useState(false);
  // The session panel's open state is remembered per screen shape.
  const shape = useScreenShape();
  const [layout, setLayout] = useShapeLayout(shape);
  const panelOpen = layout.dockOpen;

  // ⌃. and ⌃`: move between the chat, the session panel and the terminal from the keyboard.
  const focusSoon = (selector: string) => {
    let tries = 0;
    const tryFocus = () => {
      const el = document.querySelector<HTMLElement>(selector);
      if (el) el.focus();
      else if (tries++ < 20) requestAnimationFrame(tryFocus);
    };
    requestAnimationFrame(tryFocus);
  };
  const focusChat = () => {
    const box = document.querySelector<HTMLTextAreaElement>('textarea[aria-label="Message Codex"]');
    if (box && !box.disabled) box.focus();
    else document.querySelector<HTMLElement>('section[aria-label="Conversation"] [data-item-key]:last-of-type')?.focus();
  };
  const PANEL_TAB = '#session-dock [role="tab"][data-state="active"]';
  const TERMINAL_INPUT = "#session-dock .xterm-helper-textarea";
  useShortcut("panel", () => {
    const inPanel = !!document.activeElement?.closest('#session-dock [role="tablist"], #session-dock [role="tabpanel"]');
    if (!panelOpen) {
      setLayout({ dockOpen: true });
      focusSoon(PANEL_TAB);
    } else if (inPanel) {
      setLayout({ dockOpen: false });
      focusChat();
    } else {
      focusSoon(PANEL_TAB);
    }
  });
  const [termError, setTermError] = useState<string | null>(null);
  const sessionCode = useCopyValue("Session ID", id);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [confirmBypass, setConfirmBypass] = useState(false);
  const [renaming, setRenaming] = useState(false);
  // What the trust prompt does once the user trusts the folder (resume or fork).
  // `settle` answers a message waiting on this prompt (the composer keeps its text until then).
  type TrustAction = { run(): Promise<void>; settle?(error?: unknown): void };
  const trustOwner = useRef<TrustAction | null>(null);
  const [trustRetry, showTrust] = useState<TrustAction | null>(null);
  const setTrustRetry = (action: TrustAction | null) => {
    if (action && trustOwner.current) {
      const busy = new Error("A folder confirmation is already open. Finish it before trying another action.");
      if (action.settle) action.settle(busy);
      else reportError(busy);
      return;
    }
    trustOwner.current = action;
    showTrust(action);
  };
  const [edits] = useState(createBranchEdits);
  const [trusting, setTrusting] = useState(false);
  const canChat = useCan("chat");
  const canStop = useCan("stop");
  const canMode = useCan("session_mode");
  const canTerminal = useCan("terminal");
  const canOpenTerminal = canTerminal && !!detail && !detail.terminalUnavailable;
  const canDiscard = useCan("discard");
  const { data: git } = useQuery({
    queryKey: ["git", cwd],
    queryFn: () => api.get<GitStatus>(`/api/git/status${qs({ path: cwd })}`),
    enabled: !!cwd,
    staleTime: 30_000,
  });

  // An existing terminal for this session (e.g. opened in another tab).
  useEffect(() => {
    if (detail?.terminal && !terminal && detail.terminal.id !== closedTerminal.current) setTerminal(detail.terminal);
  }, [detail?.terminal, terminal]);

  const firstPrompt = useMemo(() => {
    for (const u of s.order) {
      const r = s.records[u];
      const c = r?.type === "user" ? r.message?.content : null;
      if (typeof c === "string" && c.trim() && !c.startsWith("<")) return c.split("\n")[0]!.slice(0, 120);
    }
    return null;
  }, [s.order, s.records]);
  const title = s.title ?? live?.title ?? detail?.summary?.title ?? firstPrompt ?? "New session";
  const running = s.runState === "running" || s.runState === "awaiting_input" || s.runState === "starting";
  const { data: workspaces } = useWorkspaces();
  const project = workspaces?.some((w) => w.trusted && w.exists && w.path === cwd) ? cwd : null;
  const offline = s.loaded && !s.live && !external && !terminal;
  const hasCodex = !!detail && !detail.terminalUnavailable;
  const { data: catalog, refetch } = useModels(project, hasCodex && (offline || s.live) && canChat && canMode);
  const models = hasCodex && catalog?.models?.length ? catalog.models : s.capabilities?.models;
  const model = s.model ?? (offline ? detail?.summary?.model ?? catalog?.configuredModel : null);
  const pickerModel = useComposerModel(id, canMode && canChat, models, true, s.live ? model : undefined, hasCodex ? refetch : undefined);
  const { team, executor, selectTeam } = pickerModel;
  const teamControl = canChat && canMode && !external && !terminal ? (
    <TeamPicker scope="session" project={project} running={running} team={team} executor={executor.id}
      executorUsesAntigravity={executor.routedThroughAntigravity} executorStatus={executor.status}
      selectTeam={selectTeam} />
  ) : null;
  const nativeChoice = pickerModel.nativeSolo;
  const selectedModel = modelFor(models ?? [], nativeChoice ?? model);
  const tuning = {
    model: nativeChoice ?? s.model ?? (s.effort ? selectedModel?.value ?? null : null),
    effort: offline && pickerModel.nativeEffort !== undefined ? pickerModel.nativeEffort : nativeChoice && model !== nativeChoice ? null : s.effort,
  };
  const launchOptions = { ...tuning, permissionMode: s.permissionMode, addDirs: [], name: null };
  const cost = s.lastResult?.totalCostUsd ?? detail?.summary?.costUsd ?? null;
  const commands = useMemo(() => {
    const fromCaps = s.capabilities?.commands ?? [];
    if (fromCaps.length) return fromCaps;
    return s.slashCommands.map((name) => ({ name }));
  }, [s.capabilities, s.slashCommands]);

  const openTerminal = async () => {
    setTermError(null);
    try {
      const info = await api.post<PtyInfo>("/api/terminals", { kind: "codex", session_id: id, cols: 120, rows: 32 });
      setTerminal(info);
      setTermHidden(false);
    } catch (e) {
      setTermError(errorMessage(e));
    }
  };

  useShortcut("terminal", () => {
    if (!terminal) {
      if (canOpenTerminal && !external && !running) void openTerminal();
    } else if (termHidden) {
      setTermHidden(false);
      focusSoon(TERMINAL_INPUT);
    } else if (document.activeElement?.closest(".xterm")) {
      focusChat();
    } else {
      focusSoon(TERMINAL_INPUT);
    }
  });

  const submitMessage = async (text: string, images: ImageInput[], now: boolean, changes = false) => {
    const route = pickerModel.forTurn(text, images.length > 0);
    const chosen = changes ? changesModel(route) : route;
    const send = (trustFolder: boolean) => sendMessage(id, { text, images }, { now, options: launchOptions, trustFolder, team: chosen });
    try {
      await send(false);
    } catch (e) {
      if (!isUntrustedFolder(e)) throw e;
      await new Promise<void>((resolve, reject) => setTrustRetry({
        run: () => send(true),
        settle: (error) => error === undefined ? resolve() : reject(error),
      }));
    }
  };

  const createBranch = async (body: object) => {
    try {
      const branch = await api.post<StartedSession>(`/api/sessions/${id}/fork`, body);
      if (!branch?.sessionId) throw new Error("Missing branch ID");
      return branch;
    } catch (error) {
      if (!uncertainWrite(error)) throw error;
      void qc.invalidateQueries({ queryKey: ["sessions"] });
      const failure = new Error("ExUI couldn’t confirm the branch. It may already be running. Check your sessions before retrying.", { cause: error });
      if ("at" in body) reportError(failure);
      throw failure;
    }
  };

  const fork = async (trustFolder = false) => {
    try {
      const r = await createBranch({ trustFolder, options: launchOptions });
      pickerModel.inherit(r.sessionId);
      qc.invalidateQueries({ queryKey: ["sessions"] });
      router.push(`/s?id=${r.sessionId}`);
    } catch (e) {
      if (!trustFolder && isUntrustedFolder(e)) {
        setTrustRetry({ run: () => fork(true) });
        return;
      }
      reportError(e);
    }
  };

  /** Downloads the conversation (prompts, answers, one line per tool call) as a Markdown file. */
  const exportMarkdown = async () => {
    try {
      const { fileName, markdown } = await api.get<ExportedSession>(`/api/sessions/${id}/export`);
      const url = URL.createObjectURL(new Blob([markdown], { type: "text/markdown;charset=utf-8" }));
      const a = document.createElement("a");
      a.href = url;
      a.download = fileName;
      a.click();
      setTimeout(() => URL.revokeObjectURL(url), 10_000);
    } catch (e) {
      reportError(e);
    }
  };

  /** Edit a message: a new session from just before it, with the new text (this one stays). */
  const editMessage = async (uuid: string, text: string) => {
    const chosen = pickerModel.forTurn(text);
    const run = async (trustFolder: boolean) => {
      // Codex forks immediately before the selected turn, including the first turn.
      const r = await createBranch({ at: uuid, text, options: launchOptions, trustFolder, team: chosen });
      pickerModel.inherit(r.sessionId);
      if (r.messageUuid) useSessions.getState().update(r.sessionId, (st) => addOptimistic(st, r.messageUuid!, text, []));
      qc.invalidateQueries({ queryKey: ["sessions"] });
      router.push(`/s?id=${r.sessionId}`);
    };
    try {
      await run(false);
    } catch (e) {
      if (!isUntrustedFolder(e)) throw e;
      await new Promise<void>((resolve, reject) =>
        setTrustRetry({ run: () => run(true), settle: (error) => (error === undefined ? resolve() : reject(error)) }),
      );
    }
  };
  // A stable context value: rows only re-render when editing becomes (un)available.
  const editLatest = useRef(editMessage);
  useEffect(() => {
    editLatest.current = editMessage;
  });
  const canEditMessages = canChat && !external && !!cwd;
  const teamSessionId = canChat && canMode ? id : undefined;
  const transcriptActions = useMemo(
    () => ({ teamSessionId, edits, editMessage: canEditMessages ? (uuid: string, text: string) => editLatest.current(uuid, text) : undefined }),
    [canEditMessages, teamSessionId, edits],
  );

  const changeMode = (mode: string) => {
    if (mode === "bypassPermissions") {
      setConfirmBypass(true);
      return;
    }
    pickerModel.applySetting(() => setMode(id, mode)).catch(reportError);
  };

  const header = (
    <div className="session-heading flex min-w-0 flex-1 items-center gap-1 @xl/workspace:gap-2">
      <div className="session-identity flex min-w-0 flex-1 items-center gap-1">
        {canChat
          ? <Title id={id} title={title} editing={renaming} setEditing={setRenaming} />
          : <span className="min-w-0 truncate px-1.5 text-[.925rem] font-semibold tracking-[-.025em]">{title}</span>}
        <StateLabel state={s.runState} />
      </div>
      {cwd && (
        <Tooltip content={cwd}>
          <span className="session-project hidden min-w-0 max-w-[220px] items-center gap-1 truncate px-1 py-1 text-xs text-fg-muted @3xl/workspace:flex">
            <span className="truncate">{basename(cwd)}</span>
            {git?.branch && (
              <>
                <GitBranch className="ml-1 size-3 shrink-0 text-fg-faint" aria-hidden />
                <span className="truncate">{git.branch}</span>
                {git.changed > 0 && (
                  <span className="ml-0.5 shrink-0 px-1 tabular-nums text-fg-faint" title={`${git.changed} changed files`}>
                    {git.changed}
                  </span>
                )}
              </>
            )}
          </span>
        </Tooltip>
      )}
      {cost !== null && cost > 0 && <span className="hidden shrink-0 text-[12px] tabular-nums text-fg-faint @xl/workspace:inline">{formatCost(cost)}</span>}
      <div role="group" aria-label="Session tools" className="liquid flex shrink-0 items-center rounded-full p-0.5">
        <GlassPanel />
        <div className="hidden @sm/workspace:flex"><ReadingMenu /></div>
        <IconButton label={panelOpen ? "Hide session panel" : "Show session panel"} active={panelOpen} onClick={() => setLayout({ dockOpen: !panelOpen })}>
          {shape === "tall" || shape === "phone" ? <PanelBottom className="size-4" /> : <PanelRight className="size-4" />}
        </IconButton>
        {canTerminal && (terminal || canOpenTerminal) &&
          (terminal ? (
            <IconButton label={termHidden ? "Show terminal" : "Hide terminal"} active={!termHidden} onClick={() => setTermHidden((h) => !h)}>
              <SquareTerminal className="size-4" />
            </IconButton>
          ) : (
            <div className="hidden @xl/workspace:flex">
              <IconButton label="Open in terminal" onClick={openTerminal} disabled={!!external || running}>
                <SquareTerminal className="size-4" />
              </IconButton>
            </div>
          ))}
        <Menu.Root>
          <Menu.Trigger asChild>
            <IconButton label="Session actions">
              <MoreHorizontal className="size-4" />
            </IconButton>
          </Menu.Trigger>
          <Menu.Content>
            {canChat && (
              <>
                <Menu.Item icon={<Pencil />} onSelect={() => setTimeout(() => setRenaming(true), 0)}>
                  Rename
                </Menu.Item>
                <Menu.Item icon={<GitFork />} onSelect={() => void fork()} disabled={!detail?.summary}>
                  Fork conversation
                </Menu.Item>
              </>
            )}
            {canTerminal && !terminal && detail?.terminalUnavailable && (
              <Menu.Item disabled icon={<TerminalSquare />}>{detail.terminalUnavailable}</Menu.Item>
            )}
            {canOpenTerminal && !terminal && (
              <Menu.Item icon={<TerminalSquare />} onSelect={openTerminal} disabled={!!external || running}>
                Open in terminal
              </Menu.Item>
            )}
            <Menu.Item icon={<FileDown />} onSelect={() => void exportMarkdown()} disabled={!detail?.summary}>
              Export as Markdown
            </Menu.Item>
            <Menu.Item icon={<Copy />} onSelect={sessionCode.copy}>
              Copy session ID
            </Menu.Item>
            {s.live && canStop && (
              <Menu.Item icon={<Square />} onSelect={() => api.post(`/api/sessions/${id}/stop`).catch(reportError)}>
                Stop process
              </Menu.Item>
            )}
            {(canChat || canDiscard) && <Menu.Separator />}
            {canChat && (detail?.summary?.archived ? (
              <Menu.Item
                icon={<ArchiveRestore />}
                onSelect={async () => {
                  try {
                    await api.patch(`/api/sessions/${id}`, { archived: false });
                    qc.invalidateQueries({ queryKey: ["sessions"] });
                    qc.invalidateQueries({ queryKey: ["session", id] });
                  } catch (e) {
                    reportError(e);
                  }
                }}
              >
                Unarchive
              </Menu.Item>
            ) : (
              <Menu.Item
                icon={<Archive />}
                onSelect={async () => {
                  try {
                    await api.patch(`/api/sessions/${id}`, { archived: true });
                    qc.invalidateQueries({ queryKey: ["sessions"] });
                    router.push("/");
                  } catch (e) {
                    reportError(e);
                  }
                }}
              >
                Archive
              </Menu.Item>
            ))}
            {canDiscard && (
              <Menu.Item icon={<Trash2 />} danger onSelect={() => setConfirmDelete(true)} disabled={s.live || !!external}>
                Move to Trash…
              </Menu.Item>
            )}
          </Menu.Content>
        </Menu.Root>
      </div>
    </div>
  );

  return (
    <AppShellFrame header={header}>
      <SessionWorkspace
        terminalHidden={termHidden}
        onDismiss={() => {
          setLayout({ dockOpen: false });
          setTermHidden(true);
        }}
        panel={
          panelOpen ? (
            <ErrorBoundary what="The session panel">
              <SessionPanel s={s} cwd={cwd}
                onShip={canChat && !external && !terminal && s.loaded ? (text) => submitMessage(text, [], false, true) : undefined}
                executor={!pickerModel.native} onClose={() => setLayout({ dockOpen: false })} />
            </ErrorBoundary>
          ) : null
        }
        terminal={
          terminal && canTerminal ? (
            <TerminalPanel
              key={terminal.id}
              ptyId={terminal.id}
              title="Codex"
              subtitle={basename(cwd)}
              onHide={() => setTermHidden(true)}
              onClose={() => {
                // A stale detail response must not reattach a terminal we just closed.
                closedTerminal.current = terminal.id;
                qc.setQueryData<SessionDetail>(["session", id], (old) =>
                  old?.terminal?.id === terminal.id ? { ...old, terminal: null } : old,
                );
                setTerminal((current) => current?.id === terminal.id ? null : current);
                setTermHidden(false);
                qc.invalidateQueries({ queryKey: ["session", id] });
              }}
              onExit={() => {
                qc.invalidateQueries({ queryKey: ["sessions"] });
              }}
            />
          ) : null
        }
        chat={
          <>
            <div aria-hidden className="signal-edge" data-signal={signalFor(s) ?? undefined} />
            {external && (
              <div className="mx-auto mb-2 mt-2 w-full max-w-(--prose-col) px-4">
                <div className="glass-pane flex items-center gap-3 rounded-well border border-edge px-4 py-2.5 text-[13px]">
                  <TerminalSquare className="size-4 shrink-0 text-fg-muted" aria-hidden />
                  <span className="flex-1">This session is running in a terminal.{canChat && " Fork it to continue in ExUI."}</span>
                  {canChat && (
                    <Button size="sm" onClick={() => void fork()}>
                      Fork
                    </Button>
                  )}
                </div>
              </div>
            )}
            <TranscriptActionsContext.Provider value={transcriptActions}>
              <Transcript id={id} cwd={cwd} />
            </TranscriptActionsContext.Provider>
            <Notices id={id} />
            {s.team && <TeamProgress run={s.team} />}
            {s.exit && !s.exit.expected && (
              <div className="mx-auto mb-2 w-full max-w-(--prose-col) px-4">
                <div className="rounded-well border border-danger/30 bg-danger-soft px-4 py-3 text-[13px]">
                  <p className="font-medium text-danger">Codex stopped unexpectedly{s.exit.code !== null ? ` (exit code ${s.exit.code})` : ""}.</p>
                  {s.exit.stderrTail && <pre className="code-text mt-2 max-h-32 overflow-auto whitespace-pre-wrap text-fg-muted">{s.exit.stderrTail.slice(-2000)}</pre>}
                  {canChat && <p className="mt-2 text-fg-muted">Send a message to resume where it left off.</p>}
                </div>
              </div>
            )}
            <ErrorBoundary what="Codex's request" resetKey={s.pending}>
              <InputCards sessionId={id} pending={s.pending} cwd={cwd} />
            </ErrorBoundary>
            <Composer
              cwd={cwd}
              running={running}
              disabled={!!external || !!terminal}
              disabledReason={
                terminal
                  ? termHidden
                    ? "This session is open in the terminal (hidden). Show or close the terminal to chat here."
                    : "This session is open in the terminal. Close the terminal to chat here."
                  : "Running in another window — fork to continue here."
              }
              commands={commands}
              teamBar={team ? teamControl : null}
              activeTeamPhase={s.team?.finishedAt === null ? s.team.phase : null}
              tools={!team && teamControl}
              effortPicker={
                <EffortPicker
                  model={pickerModel.native ? selectedModel : executor.model}
                  effort={pickerModel.native ? tuning.effort : executor.effort}
                  allowed={pickerModel.menu?.levels}
                  disabled={!s.loaded || !canMode || !canChat || !!external || !!terminal || (!team && running) || s.runState === "stopping"}
                  onChange={pickerModel.native ? (effort) => pickerModel.tuneNative(selectedModel?.value, effort, () => setEffort(id, effort, selectedModel?.value)).catch(reportError) : executor.tune}
                />
              }
              models={pickerModel.models}
              model={pickerModel.combined ? executor.id : nativeChoice ?? s.model ?? selectedModel?.value}
              executorMenu={pickerModel.menu}
              changingSettings={pickerModel.changingSettings}
              permissionMode={s.permissionMode}
              queue={s.queue}
              recovery={s.deliveries.filter((d) => d.state === "cancelled" || d.state === "unknown")}
              forgetRecovery={(uuid) => forgetDelivery(id, uuid)}
              suggestion={s.suggestion}
              autoFocus
              draftKey={`s:${id}`}
              onSubmit={(text, images, { now }) => submitMessage(text, images, now)}
              onInterrupt={canStop ? () => interrupt(id) : undefined}
              onModeChange={canMode || (canStop && s.live && !external && !terminal) ? changeMode : undefined}
              onModelChange={canMode && canChat && !external && !terminal ? (m) => pickerModel.choose(m, (value) => setModel(id, value)).catch(reportError) : undefined}
              onCancelQueued={canStop ? (uuid) => cancelQueued(id, uuid).catch(reportError) : undefined}
            />
            {termError && (
              <div className="mx-auto mb-2 w-full max-w-(--prose-col) px-4 text-[13px] text-danger" role="alert">
                {termError}
              </div>
            )}
          </>
        }
      />
      {sessionCode.dialog}
      <Dialog
        open={confirmDelete}
        onOpenChange={setConfirmDelete}
        title="Move this session to the Trash?"
        description="You can restore it from the macOS Trash. Files Codex changed are not touched."
      >
        <div className="flex justify-end gap-2">
          <Button onClick={() => setConfirmDelete(false)}>Cancel</Button>
          <Button
            variant="danger"
            onClick={async () => {
              try {
                await api.del(`/api/sessions/${id}`);
                qc.invalidateQueries({ queryKey: ["sessions"] });
                router.push("/");
              } catch (e) {
                setConfirmDelete(false);
                useSessions.getState().update(id, (st) => withNotice(st, "error", e instanceof ApiError ? e.message : String(e)));
              }
            }}
          >
            Move to Trash
          </Button>
        </div>
      </Dialog>
      <TrustDialog
        folder={cwd ?? ""}
        open={!!trustRetry}
        busy={trusting}
        onOpenChange={(o) => {
          if (o || trusting) return;
          trustRetry?.settle?.(new SubmitCancelled());
          setTrustRetry(null);
        }}
        onTrust={async () => {
          if (!trustRetry || trusting) return;
          setTrusting(true);
          try {
            await trustRetry.run();
            trustRetry.settle?.();
            setTrustRetry(null);
          } catch (e) {
            setTrustRetry(null);
            if (trustRetry.settle) trustRetry.settle(e);
            else reportError(e);
          } finally {
            setTrusting(false);
          }
        }}
      />
      <BypassDialog
        open={confirmBypass}
        onOpenChange={setConfirmBypass}
        onConfirm={() => pickerModel.applySetting(() => setMode(id, "bypassPermissions")).catch(reportError)}
      />
    </AppShellFrame>
  );
}

const NO_NOTICES: never[] = [];

/** How long a warning or info notice stays (errors stay until dismissed). */
const NOTICE_FADE_MS = 8000;

function Notices({ id }: { id: string }) {
  const notices = useSessions((st) => st.sessions[id]?.notices) ?? NO_NOTICES;
  // One timer per notice: a new notice must not cancel the fade of the one before it.
  const timers = useRef(new Map<number, ReturnType<typeof setTimeout>>());
  useEffect(() => {
    const live = new Set(notices.map((n) => n.id));
    for (const [noticeId, t] of timers.current) {
      if (!live.has(noticeId)) {
        clearTimeout(t);
        timers.current.delete(noticeId);
      }
    }
    for (const n of notices) {
      if (n.level === "error" || timers.current.has(n.id)) continue;
      timers.current.set(
        n.id,
        setTimeout(() => {
          timers.current.delete(n.id);
          dismiss(id, n.id);
        }, NOTICE_FADE_MS),
      );
    }
  }, [notices, id]);
  useEffect(() => {
    const all = timers.current;
    return () => all.forEach(clearTimeout);
  }, []);
  if (!notices.length) return null;
  return (
    <div className="mx-auto mb-2 flex w-full max-w-(--prose-col) flex-col gap-1.5 px-4" role="status" aria-live="polite">
      {notices.map((n) => (
        <div
          key={n.id}
          className={clsx(
            "flex items-start gap-2 rounded-well px-3.5 py-2 text-[13px]",
            n.level === "error" ? "bg-danger-soft text-fg" : n.level === "warning" ? "bg-warn-soft" : "bg-hover text-fg-muted",
          )}
        >
          <span className="flex-1">{n.message}</span>
          <button type="button" onClick={() => dismiss(id, n.id)} className="rounded p-0.5 text-fg-faint hover:text-fg" aria-label="Dismiss">
            <X className="size-3.5" />
          </button>
        </div>
      ))}
    </div>
  );
}

/** Renders the page's header into the shell's top bar. */
function AppShellFrame({ header, children }: { header: React.ReactNode; children: React.ReactNode }) {
  usePageHeader(header);
  return <div className="flex min-h-0 flex-1 flex-col">{children}</div>;
}

function SessionPage() {
  const params = useSearchParams();
  const id = params.get("id");
  if (!id) return <p className="p-8 text-[13px] text-fg-muted">No session selected.</p>;
  return <SessionView key={id} id={id} />;
}

export default function Page() {
  return (
    <AppShell header={<HeaderSlot />}>
      <Suspense>
        <SessionPage />
      </Suspense>
    </AppShell>
  );
}

