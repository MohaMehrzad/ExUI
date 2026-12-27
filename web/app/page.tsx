"use client";

import { useQuery, useQueryClient } from "@tanstack/react-query";
import clsx from "clsx";
import { ChevronDown, FolderOpen, FolderPlus, GitFork, LayoutGrid, MessageSquare } from "lucide-react";
import Link from "next/link";
import { useRouter, useSearchParams } from "next/navigation";
import { Suspense, useMemo, useState } from "react";
import { ButtonGlass } from "@/components/glass";
import { ProjectMark } from "@/components/project-mark";
import { AppShell } from "@/components/shell/app-shell";
import { ToolSetup } from "@/components/shell/tool-setup";
import { Menu } from "@/components/ui";
import { Composer, SubmitCancelled } from "@/features/composer/composer";
import { FolderPicker, TrustDialog } from "@/features/folders/folder-picker";
import { BypassDialog } from "@/features/session/bypass-dialog";
import { controlHref } from "@/features/control/nav";
import { EffortPicker } from "@/features/session/effort-picker";
import { TeamPicker } from "@/features/session/agent-team";
import { useComposerModel } from "@/lib/composer-model";
import { effortsFor, modelFor } from "@/lib/codex";
import { useModels } from "@/lib/control/queries";
import { ApiError, api, uncertainWrite } from "@/lib/api";
import { basename, relativeTime } from "@/lib/format";
import { useDoctor, useSessionsList, useWorkspaces } from "@/lib/queries";
import { addOptimistic } from "@/lib/session-reducer";
import { useCan, useSessions } from "@/lib/store";
import type { AttemptGroup, ImageInput, StartedSession } from "@/lib/types";
import { useStoredValue, writeStorage } from "@/lib/client-values";

const LAST_CWD = "exui-last-cwd";

function Home({ fromUrl }: { fromUrl: string | null }) {
  const router = useRouter();
  const qc = useQueryClient();
  const { data: workspaces } = useWorkspaces();
  const { data: sessions } = useSessionsList();
  const { data: doctor } = useDoctor();
  const saved = useStoredValue(LAST_CWD);
  const [picked, setPicked] = useState<string | null>(null);
  const firstExisting = workspaces?.find((w) => w.exists)?.path ?? null;
  // Never stick on a saved folder that no longer exists (e.g. a deleted temp or moved folder).
  const validSaved = saved && (!workspaces || workspaces.some((w) => w.path === saved && w.exists) || !firstExisting) ? saved : null;
  const canChat = useCan("chat");
  const cwd = canChat ? picked ?? fromUrl ?? validSaved ?? firstExisting : null;
  const [picker, setPicker] = useState(false);
  const [model, setModel] = useState<string | null>(null);
  const [effort, setEffort] = useState<string | null>(null);
  const canMode = useCan("session_mode");
  const [ways, setWays] = useState(1);
  const project = workspaces?.some((w) => w.trusted && w.exists && w.path === cwd) ? cwd : null;
  const { data: catalog, refetch } = useModels(project);
  const models = (catalog?.models ?? []).filter((m) => m.value && m.value !== "default");
  const pickerModel = useComposerModel("home", canChat && canMode, models, ways === 1, undefined, refetch);
  const { team, executor, selectTeam } = pickerModel;
  const nativeModel = pickerModel.nativeSolo ?? model;
  const selectedModel = modelFor(models, nativeModel || catalog?.configuredModel);
  const nativeEffort = pickerModel.nativeEffort === undefined ? effort : pickerModel.nativeEffort;
  const tuning = { model: nativeModel || null, effort: nativeEffort && (!selectedModel || effortsFor(selectedModel).some((e) => e.value === nativeEffort)) ? nativeEffort : null };
  const [mode, setMode] = useState("default");
  const { data: attemptGroups } = useQuery({ queryKey: ["attempts", "recent"], queryFn: () => api.get<AttemptGroup[]>("/api/attempts?limit=100"), refetchInterval: (q) => q.state.data?.some((g) => g.status === "preparing") ? 2500 : false });
  const openAttempts = (attemptGroups ?? []).filter((g) => g.status === "interrupted" || g.status === "preparing" || g.status === "open");
  // A message waiting on the trust prompt; `settle` tells the composer whether it was sent.
  const [trust, setTrust] = useState<{ folder: string; retry(): Promise<void>; settle(error?: unknown): void } | null>(null);
  const [confirmBypass, setConfirmBypass] = useState(false);
  const [trusting, setTrusting] = useState(false);
  const teamControl = canChat && canMode && ways === 1 ? <TeamPicker project={project} scope="home" team={team}
    executor={executor.id} executorUsesAntigravity={executor.routedThroughAntigravity} executorStatus={executor.status}
    selectTeam={selectTeam} /> : null;

  const choose = (path: string) => {
    setPicked(path);
    writeStorage(LAST_CWD, path);
  };

  const recentFolders = useMemo(() => (workspaces ?? []).filter((w) => w.exists).slice(0, 8), [workspaces]);
  const pathLabel = workspaces?.find((w) => w.path === cwd)?.displayPath ?? cwd ?? "";
  const pathParts = pathLabel.split("/").filter(Boolean);
  const locationLabel = pathLabel.length > 42 && pathParts.length > 2 ? "…/" + pathParts.slice(-2).join("/") : pathLabel;
  const recent = useMemo(() => (sessions ?? []).filter((s) => !cwd || s.cwd === cwd).slice(0, 5), [sessions, cwd]);
  const needsSetup = canChat && doctor?.checks.some((c) => !c.ok && c.id === "cli");
  const auth = canChat && doctor?.checks.find((c) => !c.ok && c.id === "auth");
  const signInWithAgy = auth && (auth.fix === "agy-login" || !doctor?.cli.found);

  /** Resolves once the message was sent; waits on the trust prompt first when the folder needs it. */
  const askTrust = (folder: string, text: string, images: ImageInput[], chosen: ReturnType<typeof pickerModel.forTurn>) =>
    new Promise<void>((resolve, reject) => setTrust({
      folder,
      // Retain the folder, launch options and sharing choice from the original submission.
      retry: () => start(text, images, chosen, folder, true),
      settle: (error) => (error === undefined ? resolve() : reject(error)),
    }));

  const start = async (text: string, images: ImageInput[], chosen: ReturnType<typeof pickerModel.forTurn>, folder: string, trustFolder = false): Promise<void> => {
    if (!trustFolder) {
      // Ask before the first run in a folder (the server enforces this too).
      const ws = await api.post<{ path: string; trusted: boolean }>("/api/workspaces", { path: folder });
      // A link can name a symlink. Confirm and launch the exact canonical folder returned by the Mac.
      if (!ws.path) throw new Error("ExUI couldn’t verify this folder. Choose it again.");
      folder = ws.path;
      if (!ws.trusted) return askTrust(folder, text, images, chosen);
    }
    if (ways > 1 && team) throw new Error("Choose one way to start an agent team.");
    if (ways > 1 && images.length) throw new Error("Images go with a single session; pick 1 way to attach them.");
    try {
      if (ways > 1) {
        // Each attempt runs in its own worktree with the chosen model and effort.
        const group = await api.post<AttemptGroup>("/api/attempts", {
          cwd: folder,
          text,
          count: ways,
          options: { permissionMode: mode === "default" ? null : mode, ...tuning, addDirs: [], name: null },
          trustFolder,
        });
        choose(folder);
        qc.invalidateQueries({ queryKey: ["sessions"] });
        qc.invalidateQueries({ queryKey: ["attempts"] });
        router.push(`/attempts?id=${group.id}`);
        return;
      }
      const r = await api.post<StartedSession>("/api/sessions", { cwd: folder, text, images, options: { permissionMode: mode, ...tuning }, trustFolder, team: chosen });
      pickerModel.inherit(r.sessionId);
      if (r.messageUuid) useSessions.getState().update(r.sessionId, (s) => addOptimistic(s, r.messageUuid!, text, images));
      choose(folder);
      qc.invalidateQueries({ queryKey: ["sessions"] });
      router.push(`/s?id=${r.sessionId}`);
    } catch (e) {
      if (ways > 1) void qc.invalidateQueries({ queryKey: ["attempts"] });
      if (!trustFolder && e instanceof ApiError && e.code === "untrusted_folder") return askTrust(folder, text, images, chosen);
      if (uncertainWrite(e)) {
        void qc.invalidateQueries({ queryKey: ["sessions"] });
        const list = ways > 1 ? "attempts" : "sessions";
        throw new Error(`ExUI couldn’t confirm the launch. It may already be running. Check your ${list} before retrying.`, { cause: e });
      }
      throw e;
    }
  };

  // Bypass needs the same confirmation here as in a running session.
  const changeMode = (m: string) => (m === "bypassPermissions" ? setConfirmBypass(true) : setMode(m));

  const folderChip = !canChat ? null : !cwd ? (
    <button type="button" data-glass-host="" className="compose-chip choose-project ink-action" onClick={() => setPicker(true)}>
      <ButtonGlass tinted />
      <FolderOpen className="size-4 shrink-0" aria-hidden />
      Choose folder
    </button>
  ) : (
    <Menu.Root>
      <Menu.Trigger asChild>
        <button type="button" data-glass-host="" className="compose-chip chosen-project" aria-label={`Folder: ${basename(cwd)}`} aria-describedby="start-guide" title={cwd}>
          <ButtonGlass pull={false} />
          <FolderOpen className="size-4 shrink-0" aria-hidden />
          <span className="truncate">{basename(cwd)}</span>
          <ChevronDown className="size-3 shrink-0 opacity-60" />
        </button>
      </Menu.Trigger>
      <Menu.Content align="start" className="w-[min(340px,calc(100vw-1rem))]">
        <Menu.Label>Current folder</Menu.Label>
        <p className="px-2.5 pb-2 text-[.8rem] leading-relaxed wrap-anywhere">{cwd}</p>
        <Menu.Separator />
        {recentFolders.length > 0 && <Menu.Label>Recent folders</Menu.Label>}
        {recentFolders.map((w) => (
          <Menu.Item key={w.path} onSelect={() => choose(w.path)} hint={w.path === cwd ? "✓" : undefined}>
            <span className="block truncate">{w.name}</span>
            <span className="block whitespace-normal text-xs wrap-anywhere text-fg-faint">{w.displayPath}</span>
          </Menu.Item>
        ))}
        {recentFolders.length > 0 && <Menu.Separator />}
        <Menu.Item icon={<FolderPlus />} onSelect={() => setPicker(true)}>
          Browse…
        </Menu.Item>
      </Menu.Content>
    </Menu.Root>
  );

  return (
    <div className="start-page relative isolate flex min-h-0 flex-1 flex-col overflow-y-auto">
      <div data-glass-skip="" className="mx-auto flex w-full max-w-[810px] flex-1 flex-col justify-center pb-[min(12dvh,7rem)] pt-5 short:justify-start short:py-3">
        <div className="start-heading" data-returning={recent.length > 0 || openAttempts.length > 0}>
          <ProjectMark className="start-mark" />
          {needsSetup ? <ToolSetup /> : !canChat ? (
            <>
              <h1>Your sessions</h1>
              <p className="start-guide">{recent.length
                ? "Choose a session below to follow the conversation."
                : "When someone starts a session on your Mac, you’ll see it here."}</p>
              <Link href="/board" data-glass-host="" className="action ink-action mt-5 inline-flex items-center gap-2 text-sm font-semibold hover:opacity-90">
                <ButtonGlass tinted />
                <LayoutGrid className="size-4" aria-hidden /> Open session board
              </Link>
            </>
          ) : (
            <>
              <h1>What should we work on?</h1>
              <p id="start-guide" className="start-guide">
                {!cwd ? "Choose a folder on your Mac, then describe a task." : (
                  <>Working in <span title={cwd} className="font-semibold text-fg">{locationLabel}</span></>
                )}
              </p>
              {auth && (
                <div className="mt-4 flex flex-wrap items-center justify-center gap-x-3 gap-y-1 text-sm">
                  <span className="text-fg-muted">{signInWithAgy ? "Connect on your Mac to start." : auth.title}</span>
                  <Link href={controlHref(signInWithAgy ? "advanced" : "account")}
                    className="action glass-raised inline-flex items-center rounded-full border border-edge font-semibold hover:bg-float">
                    {signInWithAgy ? "Sign in to Antigravity" : "Sign in to Codex"}
                  </Link>
                </div>
              )}
            </>
          )}
        </div>
        {/* A late health check must not discard a draft or an attachment already being composed. */}
        {canChat && (
          <div className={needsSetup ? "hidden" : "contents"}>
            <Composer
              home
              cwd={cwd}
              autoFocus={!needsSetup}
              placeholder={team ? "Ask your team…" : !cwd ? "Describe what you’d like to do…" : pickerModel.combined && executor.routedThroughAntigravity ? "Ask Antigravity about this project…" : "Ask Codex about this project…"}
              teamBar={team ? teamControl : null}
              folder={folderChip}
              tools={(
                <>
                  {!team && teamControl}
                  {(!team || ways > 1) && <WaysChip ways={ways} onChange={setWays} />}
                </>
              )}
              effortPicker={(!pickerModel.native
                ? <EffortPicker model={executor.model} effort={executor.effort} allowed={executor.levels} onChange={executor.tune} />
                : <EffortPicker model={selectedModel} effort={tuning.effort} onChange={(v) => void pickerModel.tuneNative(selectedModel?.value, v, () => setEffort(v ?? ""))} />)}
              permissionMode={mode}
              onModeChange={changeMode}
              models={pickerModel.combined ? pickerModel.models : models.length ? [{ value: "", displayName: "Model" }, ...models] : undefined}
              model={pickerModel.combined ? executor.id : nativeModel ?? ""}
              executorMenu={pickerModel.menu}
              onModelChange={(v) => void pickerModel.choose(v, (m) => { setModel(m); setEffort(""); })}
              draftKey="home"
              onSubmit={(text, images) => {
                if (!cwd) {
                  setPicker(true);
                  throw new SubmitCancelled();
                }
                const chosen = pickerModel.forTurn(text, images.length > 0);
                return start(text, images, chosen, cwd);
              }}
            />
            {ways > 1 && (
              <p className="mt-1 px-4 text-center text-[12px] text-fg-muted md:px-6">
                {ways} sessions, each in its own copy of the repository from your last commit (uncommitted changes aren&apos;t copied). {mode === "default" ? "Codex can edit each copy. Actions needing extra permission are blocked." : "Each copy uses the selected permission mode."}
              </p>
            )}
          </div>
        )}
        {openAttempts.length > 0 && (
          <div className="mx-auto mt-6 w-full max-w-[700px] px-4">
            <h2 className="mb-1.5 truncate px-3 text-[.825rem] font-semibold tracking-[-.01em] text-fg-muted">Attempts to compare</h2>
            <ul>
              {openAttempts.map((g) => (
                <li key={g.id}>
                  <Link href={`/attempts?id=${g.id}`} className="flex min-h-11 items-center gap-3 rounded-control px-3 py-1.5 text-sm transition-colors hover:bg-hover">
                    <GitFork className="size-3.5 shrink-0 text-fg-faint" aria-hidden />
                    <span className="min-w-0 flex-1 truncate">{g.prompt}</span>
                    <span className="max-w-[55%] truncate text-xs text-fg-faint">
                      {g.status === "interrupted" ? "Interrupted setup" : g.status === "preparing" ? "Starting" : `${g.attempts.length} ways`} · {basename(g.repo)}
                    </span>
                  </Link>
                </li>
              ))}
            </ul>
          </div>
        )}
        {recent.length > 0 && (
          <div className="mx-auto mt-6 w-full max-w-[700px] px-4">
            <h2 className="mb-1.5 truncate px-3 text-[.825rem] font-semibold tracking-[-.01em] text-fg-muted">Recent{cwd ? ` in ${basename(cwd)}` : ""}</h2>
            <ul>
              {recent.map((s) => (
                <li key={s.sessionId}>
                  <Link href={`/s?id=${s.sessionId}`} className="flex min-h-11 items-center gap-3 rounded-control px-3 py-1.5 text-sm transition-colors hover:bg-hover">
                    <MessageSquare className="size-4 shrink-0 text-fg-faint" aria-hidden />
                    <span className="min-w-0 flex-1 truncate">{s.title}</span>
                    <span className="shrink-0 text-[12px] tabular-nums text-fg-faint">{relativeTime(s.updatedAt)}</span>
                  </Link>
                </li>
              ))}
            </ul>
          </div>
        )}
      </div>
      <FolderPicker open={picker} onOpenChange={setPicker} onPick={choose} initial={cwd} />
      <TrustDialog
        folder={trust?.folder ?? ""}
        open={!!trust}
        busy={trusting}
        onOpenChange={(o) => {
          if (o || trusting) return;
          trust?.settle(new SubmitCancelled());
          setTrust(null);
        }}
        onTrust={async () => {
          if (!trust || trusting) return;
          setTrusting(true);
          try {
            await trust.retry();
            trust.settle();
          } catch (e) {
            trust.settle(e);
          } finally {
            setTrust(null);
            setTrusting(false);
          }
        }}
      />
      <BypassDialog open={confirmBypass} onOpenChange={setConfirmBypass} onConfirm={() => setMode("bypassPermissions")} />
    </div>
  );
}

/** How many ways to try the prompt: one session, or 2–4 side by side in their own copies. */
function WaysChip({ ways, onChange }: { ways: number; onChange(n: number): void }) {
  return (
    <Menu.Root>
      <Menu.Trigger asChild>
        <button
          type="button"
          className={clsx("compose-chip compare-chip", ways > 1 && "bg-accent-soft text-accent")}
          title="Compare different solutions in separate copies of your repository"
          aria-label={ways > 1 ? `Try ${ways} ways` : "Compare solutions. Try one way or several, side by side."}
        >
          <GitFork className="size-3.5 shrink-0" />
          <span className={ways === 1 ? "compare-label" : undefined}>{ways > 1 ? `${ways} ways` : "Compare"}</span>
          <ChevronDown className="size-3 shrink-0 opacity-60" />
        </button>
      </Menu.Trigger>
      <Menu.Content align="start">
        <Menu.Label>Compare solutions</Menu.Label>
        <p className="max-w-[17rem] px-2.5 pb-2 text-xs leading-relaxed text-fg-muted">Multiple sessions use separate copies of your last Git commit. Save your changes in a commit first.</p>
        {[1, 2, 3, 4].map((n) => (
          <Menu.Item key={n} onSelect={() => onChange(n)} hint={n === ways ? "✓" : undefined}>
            {n === 1 ? "One way (a normal session)" : `${n} ways, side by side`}
          </Menu.Item>
        ))}
      </Menu.Content>
    </Menu.Root>
  );
}

/** Re-mounts Home when the sidebar asks for a specific folder (`/?cwd=…`). */
function HomeRoute() {
  const fromUrl = useSearchParams().get("cwd");
  return <Home key={fromUrl ?? ""} fromUrl={fromUrl} />;
}

export default function Page() {
  return (
    <AppShell>
      <Suspense>
        <HomeRoute />
      </Suspense>
    </AppShell>
  );
}
