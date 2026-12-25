"use client";

import { useQuery, useQueryClient } from "@tanstack/react-query";
import clsx from "clsx";
import { AlertTriangle, ChevronDown, FolderOpen, FolderPlus, GitFork } from "lucide-react";
import Link from "next/link";
import { useRouter, useSearchParams } from "next/navigation";
import { Suspense, useMemo, useState } from "react";
import { AppShell } from "@/components/shell/app-shell";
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
import { ApiError, api } from "@/lib/api";
import { basename, relativeTime, shortPath } from "@/lib/format";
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
  const cwd = picked ?? fromUrl ?? validSaved ?? firstExisting;
  const [picker, setPicker] = useState(false);
  const [model, setModel] = useState<string | null>(null);
  const [effort, setEffort] = useState<string | null>(null);
  const canChat = useCan("chat");
  const canMode = useCan("session_mode");
  const [ways, setWays] = useState(1);
  const project = workspaces?.some((w) => w.trusted && w.exists && w.path === cwd) ? cwd : null;
  const { data: catalog } = useModels(project);
  const models = (catalog?.models ?? []).filter((m) => m.value && m.value !== "default");
  const pickerModel = useComposerModel("home", canChat && canMode, models, ways === 1);
  const { team, executor, selectTeam } = pickerModel;
  const nativeModel = pickerModel.solo?.startsWith("gpt-") && pickerModel.combined ? pickerModel.solo : model;
  const selectedModel = modelFor(models, nativeModel || catalog?.configuredModel);
  const tuning = { model: nativeModel || null, effort: effort && effortsFor(selectedModel).some((e) => e.value === effort) ? effort : null };
  const [mode, setMode] = useState("default");
  const { data: attemptGroups } = useQuery({ queryKey: ["attempts", "recent"], queryFn: () => api.get<AttemptGroup[]>("/api/attempts?limit=5") });
  const openAttempts = (attemptGroups ?? []).filter((g) => g.status === "open");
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
  const recent = useMemo(() => (sessions ?? []).filter((s) => !cwd || s.cwd === cwd).slice(0, 5), [sessions, cwd]);
  const blocking = doctor?.checks.filter((c) => !c.ok && (c.id === "cli" || c.id === "auth")) ?? [];

  /** Resolves once the message was sent; waits on the trust prompt first when the folder needs it. */
  const askTrust = (text: string, images: ImageInput[], chosen: ReturnType<typeof pickerModel.forTurn>) =>
    new Promise<void>((resolve, reject) => setTrust({
      folder: cwd ?? "",
      // Retain the folder, launch options and sharing choice from the original submission.
      retry: () => start(text, images, chosen, true),
      settle: (error) => (error === undefined ? resolve() : reject(error)),
    }));

  const start = async (text: string, images: ImageInput[], chosen: ReturnType<typeof pickerModel.forTurn>, trustFolder = false): Promise<void> => {
    if (!cwd) throw new Error("Choose a folder first.");
    if (!trustFolder) {
      // Ask before the first run in a folder (the server enforces this too).
      const ws = await api.post<{ path: string; trusted: boolean }>("/api/workspaces", { path: cwd });
      if (!ws.trusted) return askTrust(text, images, chosen);
    }
    try {
      if (ways > 1) {
        if (team) throw new Error("Choose one way to start an agent team.");
        if (images.length) throw new Error("Images go with a single session; pick 1 way to attach them.");
        // Each attempt runs in its own worktree with the chosen model and effort.
        const group = await api.post<AttemptGroup>("/api/attempts", {
          cwd,
          text,
          count: ways,
          options: { permissionMode: mode === "default" ? null : mode, ...tuning, addDirs: [], name: null },
          trustFolder,
        });
        choose(cwd);
        qc.invalidateQueries({ queryKey: ["sessions"] });
        qc.invalidateQueries({ queryKey: ["attempts"] });
        router.push(`/attempts?id=${group.id}`);
        return;
      }
      const r = await api.post<StartedSession>("/api/sessions", { cwd, text, images, options: { permissionMode: mode, ...tuning }, trustFolder, team: chosen });
      pickerModel.inherit(r.sessionId);
      if (r.messageUuid) useSessions.getState().update(r.sessionId, (s) => addOptimistic(s, r.messageUuid!, text, images));
      choose(cwd);
      qc.invalidateQueries({ queryKey: ["sessions"] });
      router.push(`/s?id=${r.sessionId}`);
    } catch (e) {
      if (!trustFolder && e instanceof ApiError && e.code === "untrusted_folder") return askTrust(text, images, chosen);
      throw e;
    }
  };

  // Bypass needs the same confirmation here as in a running session.
  const changeMode = (m: string) => (m === "bypassPermissions" ? setConfirmBypass(true) : setMode(m));

  const folderChip = (
    <Menu.Root>
      <Menu.Trigger asChild>
        <button type="button" className="flex h-7 max-w-[220px] items-center gap-1.5 rounded-lg px-2 text-[12.5px] text-fg-muted hover:bg-subtle" aria-label="Folder">
          <FolderOpen className="size-3.5 shrink-0" />
          <span className="truncate">{cwd ? basename(cwd) : "Choose folder"}</span>
          <ChevronDown className="size-3 shrink-0 opacity-60" />
        </button>
      </Menu.Trigger>
      <Menu.Content align="start" className="max-w-[320px]">
        {recentFolders.length > 0 && <Menu.Label>Recent folders</Menu.Label>}
        {recentFolders.map((w) => (
          <Menu.Item key={w.path} onSelect={() => choose(w.path)} hint={w.path === cwd ? "✓" : undefined}>
            <span className="block truncate">{w.name}</span>
            <span className="block truncate text-[11px] text-fg-faint">{w.displayPath}</span>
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
    <div className="flex min-h-0 flex-1 flex-col overflow-y-auto">
      <div className="mx-auto flex w-full max-w-(--prose-col) flex-1 flex-col justify-center px-1 pb-[min(8dvh,5rem)] pt-6 short:justify-start short:pt-3">
        {blocking.length > 0 && (
          <div className="mx-3 mb-6 rounded-well border border-warn/40 bg-warn-soft p-4 md:mx-6">
            <div className="flex items-start gap-3">
              <AlertTriangle className="mt-0.5 size-4 shrink-0 text-warn" aria-hidden />
              <div className="space-y-3 text-[13.5px]">
                {blocking.map((c) => (
                  <div key={c.id}>
                    <p className="font-medium">{c.title}</p>
                    <p className="mt-0.5 text-fg-muted">{c.detail}</p>
                    {/* Signing in lives under Account; a missing CLI is diagnosed by Doctor (Advanced). */}
                    <Link
                      href={controlHref(c.id === "auth" ? "account" : "advanced")}
                      className="mt-1.5 inline-block font-medium text-accent underline-offset-2 hover:underline"
                    >
                      {c.id === "auth" ? "Sign in to Codex" : "Open Doctor"}
                    </Link>
                  </div>
                ))}
              </div>
            </div>
          </div>
        )}
        <h1 className="mb-5 px-4 text-center text-[28px] font-semibold tracking-[-0.015em] md:px-6 short:mb-3 short:text-[20px]">What should we work on?</h1>
        <Composer
          cwd={cwd}
          disabled={!canChat}
          disabledReason="View only: this device can't start sessions."
          autoFocus
          placeholder={cwd ? `Ask ${team ? "your team" : executor.routedThroughAntigravity ? "Antigravity" : "Codex"} to do something in ${basename(cwd)}…` : "Choose a folder to start"}
          teamBar={team ? teamControl : null}
          leading={
            <>
              {folderChip}
              {(!team || ways > 1) && <WaysChip ways={ways} onChange={setWays} />}
              {!team && teamControl}
              {canChat && (!pickerModel.native
                ? <EffortPicker model={executor.model} effort={executor.effort} allowed={executor.levels} onChange={executor.tune} />
                : <EffortPicker model={selectedModel} effort={tuning.effort} onChange={(v) => setEffort(v ?? "")} />)}
            </>
          }
          permissionMode={mode}
          onModeChange={canChat ? changeMode : undefined}
          models={pickerModel.combined ? pickerModel.models : models.length ? [{ value: "", displayName: "Model" }, ...models] : undefined}
          model={pickerModel.combined ? executor.id : model ?? ""}
          executorMenu={pickerModel.menu}
          onModelChange={canChat ? (v) => void pickerModel.choose(v, (m) => { setModel(m); setEffort(""); }) : undefined}
          draftKey="home"
          onSubmit={(text, images) => {
            const chosen = pickerModel.forTurn(text, images.length > 0);
            return start(text, images, chosen);
          }}
        />
        {cwd && (
          <p className="mt-1 px-4 text-center text-[12px] text-fg-faint md:px-6">
            {shortPath(cwd)}
          </p>
        )}
        {ways > 1 && (
          <p className="mt-1 px-4 text-center text-[12px] text-fg-muted md:px-6">
            {ways} sessions, each in its own copy of the repository from your last commit (uncommitted changes aren&apos;t copied). {mode === "default" ? "Codex can edit each copy. Actions needing extra permission are blocked." : "Each copy uses the selected permission mode."}
          </p>
        )}
        {openAttempts.length > 0 && (
          <div className="mx-auto mt-8 w-full max-w-xl px-4">
            <h2 className="mb-2 px-2 text-xs font-medium text-fg-muted">Attempts to compare</h2>
            <ul>
              {openAttempts.map((g) => (
                <li key={g.id}>
                  <Link href={`/attempts?id=${g.id}`} className="flex h-9 items-center gap-3 rounded-control px-2 text-[13.5px] transition-colors hover:bg-hover pointer-coarse:h-11">
                    <GitFork className="size-3.5 shrink-0 text-fg-faint" aria-hidden />
                    <span className="min-w-0 flex-1 truncate">{g.prompt}</span>
                    <span className="shrink-0 text-[12px] text-fg-faint">
                      {g.attempts.length} ways · {basename(g.repo)}
                    </span>
                  </Link>
                </li>
              ))}
            </ul>
          </div>
        )}
        {recent.length > 0 && (
          <div className="mx-auto mt-10 w-full max-w-xl px-4">
            <h2 className="mb-2 px-2 text-xs font-medium text-fg-muted">Recent{cwd ? ` in ${basename(cwd)}` : ""}</h2>
            <ul>
              {recent.map((s) => (
                <li key={s.sessionId}>
                  <Link href={`/s?id=${s.sessionId}`} className="flex h-9 items-center gap-3 rounded-control px-2 text-[13.5px] transition-colors hover:bg-hover pointer-coarse:h-11">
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
          if (o) return;
          trust?.settle(new SubmitCancelled());
          setTrust(null);
        }}
        onTrust={async () => {
          if (!trust) return;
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
          className={clsx("flex h-7 items-center gap-1.5 rounded-lg px-2 text-[12.5px] hover:bg-subtle", ways > 1 ? "text-accent" : "text-fg-muted")}
          aria-label={ways > 1 ? `Try ${ways} ways` : "Try one way (or several, side by side)"}
        >
          <GitFork className="size-3.5 shrink-0" />
          <span>{ways > 1 ? `${ways} ways` : "1 way"}</span>
          <ChevronDown className="size-3 shrink-0 opacity-60" />
        </button>
      </Menu.Trigger>
      <Menu.Content align="start">
        <Menu.Label>Try it…</Menu.Label>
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
