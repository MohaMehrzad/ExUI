"use client";

import { Check, CircleAlert, History, Lock, TerminalSquare } from "lucide-react";
import { useMemo, useState } from "react";
import { CodeEditor } from "@/components/control/code-editor";
import { Badge, ConfirmDialog, ErrorBox, KeyValueEditor, Notice, PageHeader, Row, Section, Segmented, SkeletonRows, SourceChip, type KeyValue } from "@/components/control/kit";
import { Button, Dialog, Menu } from "@/components/ui";
import { FolderPicker } from "@/features/folders/folder-picker";
import { TerminalDialog } from "@/features/terminal/terminal-panel";
import { ApiError, api } from "@/lib/api";
import { useControlDraft } from "@/lib/control/draft";
import { fetchSettingsVersion, settingsFile, useSettings, useSettingsHistory, useSettingsReplace, type CliSettings } from "@/lib/control/queries";
import { timeAgo } from "@/lib/format";
import { InstallGuides } from "@/components/shell/tool-setup";
import { useCan } from "@/lib/store";
import { useDoctor, useMe } from "@/lib/queries";
import { errorMessage, toast } from "@/lib/toast";
import type { JobInfo, PtyInfo, Scope } from "@/lib/types";
import { pointer, useSettingsEditor, WriteTargetPicker, type SettingsEditor } from "@/features/control/common";
import { ProjectArchive } from "@/features/control/archive";
import { ExuiUpdates } from "@/features/control/exui-updates";
import { JobProgress, useJobRunner } from "@/features/control/jobs";
import type { SectionProps } from "@/features/control/shell";

// ---------- environment ----------

const environmentPath = ["shell_environment_policy", "set"];
const sameRows = (a: KeyValue[], b: KeyValue[]) =>
  a.length === b.length && a.every((row, i) => row.key === b[i]?.key && row.value === b[i]?.value && row.masked === b[i]?.masked);

function variables(rows: KeyValue[]) {
  // A masked row still carries its original value, even after a rename.
  return Object.fromEntries(rows.map((row) => [row.key, row.value]));
}

function mergeVariables(original: KeyValue[], draft: KeyValue[], latest: KeyValue[]) {
  const before = new Map(original.map((r) => [r.key, r.value]));
  const edited = new Map(draft.map((r) => [r.key, r]));
  const merged = new Map(latest.map((r) => [r.key, r]));
  const conflicts: string[] = [];
  for (const key of new Set([...before.keys(), ...edited.keys()])) {
    const next = edited.get(key);
    const current = merged.get(key)?.value;
    if (before.get(key) === next?.value || current === next?.value) continue;
    if (current !== before.get(key)) conflicts.push(key);
    if (next) merged.set(key, next);
    else merged.delete(key);
  }
  return { rows: [...merged.values()], conflicts };
}

function Environment({ ed }: { ed: SettingsEditor }) {
  const file = ed.targetFile;
  const ownJson = JSON.stringify(ed.own<Record<string, string>>(environmentPath) ?? {});
  const initial = useMemo(() => Object.entries(JSON.parse(ownJson) as Record<string, string>)
    .map(([key, value]) => ({ key, value, masked: true, originalKey: key })), [ownJson]);
  const draft = useControlDraft<KeyValue[]>(JSON.stringify(["env", ed.project, ed.target, file?.path]), initial, file?.hash ?? "", sameRows);
  const rows = draft.value;
  const invalid = rows.some((r) => !r.key.trim() || /[=\0]/.test(r.key) || typeof r.value !== "string")
    || new Set(rows.map((r) => r.key)).size !== rows.length;
  const merged = draft.changed && !invalid ? mergeVariables(draft.original, rows, initial) : null;
  const inherited = Object.keys(ed.get<Record<string, string>>(environmentPath) ?? {})
    .filter((k) => !initial.some((row) => row.key === k));

  const save = () => draft.save(async (entries, hash) => {
    const path = pointer(environmentPath);
    return ed.ops([entries.length ? { op: "set", path, value: variables(entries) } : { op: "remove", path }], "Environment saved", hash);
  }).catch(() => { /* The settings mutation reports the failure. */ });

  return (
    <Section title="Environment variables" description="Codex adds these variables when launching shell commands. Use the credentials manager for secrets.">
      <div className="py-3">
        <KeyValueEditor entries={rows} onChange={draft.set} onReveal={async (_, row) => row.value} />
        {inherited.length > 0 && <p className="mt-2 text-[12px] text-fg-faint">Also set elsewhere: {inherited.join(", ")}</p>}
        {invalid && <p role="alert" className="mt-2 text-[12px] text-danger">Use a unique name for each variable. Names cannot be empty or include an equals sign.</p>}
        {draft.changed && (
          <Notice tone="warn">
            {!merged ? "This file changed. Fix the variable names before merging." : merged.conflicts.length ?
              `These variables also changed on disk — ${merged.conflicts.join(", ")}. Keep your edits to these keys or discard this draft. Other updates stay intact.` :
              "This file changed. Merge the latest variables and review them before saving."}
          </Notice>
        )}
        {draft.dirty && (
          <div className="mt-3 flex flex-wrap gap-2">
            {merged && <Button size="sm" onClick={() => draft.rebase(merged.rows)}>
              {merged.conflicts.length ? "Keep my edits for review" : "Merge latest variables"}
            </Button>}
            <Button variant="primary" size="sm" loading={draft.saving} disabled={!file || file.readOnly || invalid || draft.changed || ed.saving || ed.locked(environmentPath)}
              onClick={save}>Save variables</Button>
            <Button variant="ghost" size="sm" disabled={draft.saving} onClick={draft.discard}>Discard</Button>
          </div>
        )}
      </div>
    </Section>
  );
}

// ---------- updates ----------

function CodexUpdates() {
  const { data: doctor } = useDoctor();
  const runner = useJobRunner();
  return (
    <Section title="Codex">
      <Row title="Version" description={doctor?.cli.version ? `${doctor.cli.version}` : "Not found"}>
        <Button size="sm" disabled={runner.job?.status === "running"} onClick={() => runner.run("Couldn't start the update", () => api.post<{ job: JobInfo }>("/api/control/cli/update"))}>
          Update Codex
        </Button>
      </Row>
      {runner.job && (
        <div className="pb-3">
          <JobProgress job={runner.job} compact />
        </div>
      )}
    </Section>
  );
}

// ---------- all settings ----------

const SCOPE_LABEL: Record<Scope, string> = { user: "All projects", project: "Project · team", local: "Project · only me", managed: "Organization" };

function RawEditor({ project }: { project: string | null }) {
  const { data, isLoading, error, refetch } = useSettings(project);
  const replace = useSettingsReplace();
  const [scope, setScopeRaw] = useState<Scope>(project ? "project" : "user");
  const file = settingsFile(data, scope);
  const draft = useControlDraft(JSON.stringify(["settings", project, scope, file?.path]), file?.content ?? "", file?.hash ?? "");
  const { value: current, set: setText, dirty } = draft;
  const [conflict, setConflict] = useState<{ hash: string; scope: Scope } | null>(null);
  const [historyOpen, setHistoryOpen] = useState(false);
  const canConfigure = useCan("configure");
  const history = useSettingsHistory(scope, project, canConfigure && historyOpen);
  const scopes = (data?.files ?? []).map((f) => f.scope);
  const save = async (replaceHash?: string) => {
    if (!file || file.readOnly || !dirty || draft.saving) return;
    try {
      await draft.save(async (content, baseHash) => {
        const saved = await replace.mutateAsync({ project, scope, baseHash, content });
        toast.success("Settings saved", { description: saved.validated ? "Codex checked them." : "Saved. Codex couldn't check them right now." });
        return saved.file;
      }, replaceHash);
    } catch (e) {
      if (e instanceof ApiError && e.status === 409) {
        const fresh = await refetch();
        const latest = settingsFile(fresh.data, scope);
        if (fresh.isSuccess && latest && replaceHash === undefined) setConflict({ hash: latest.hash, scope });
        else toast.error("Settings changed again", "No changes were saved. Review the latest file before retrying.");
      } else toast.error("Couldn't save", errorMessage(e));
    }
  };

  if (error) return <ErrorBox error={error} retry={() => refetch()} />;
  if (isLoading || !data) return <SkeletonRows rows={4} />;
  return (
    <Section
      title="Settings files"
      description="The files themselves, for anything without a control above. Edit the complete TOML file. New sessions load saved changes."
      actions={canConfigure &&
        <Menu.Root onOpenChange={setHistoryOpen}>
          <Menu.Trigger asChild>
            <Button variant="ghost" size="sm" disabled={!file?.exists}>
              <History className="size-3.5" aria-hidden /> History
            </Button>
          </Menu.Trigger>
          <Menu.Content>
            <Menu.Label>Earlier versions</Menu.Label>
            {history.isError && <Menu.Item disabled>Unable to load settings history</Menu.Item>}
            {history.isLoading && <Menu.Item disabled>Loading…</Menu.Item>}
            {history.data?.versions.length === 0 && <Menu.Item disabled>No earlier versions yet</Menu.Item>}
            {history.data?.versions.map((v) => (
              <Menu.Item
                key={v.id}
                onSelect={async () => {
                  try {
                    const r = await fetchSettingsVersion(scope, project, v.id);
                    if (!draft.setIfCurrent(r.content)) return toast.info("Kept your newer edits");
                    toast.info("Earlier version loaded", { description: "Review it, then Save to restore it." });
                  } catch (e) {
                    toast.error("Couldn't load earlier settings", errorMessage(e));
                  }
                }}
              >
                {timeAgo(v.savedAt)}
              </Menu.Item>
            ))}
          </Menu.Content>
        </Menu.Root>
      }
    >
      <div className="py-3">
        <div className="mb-3 flex flex-wrap items-center gap-2">
          <Segmented label="File" disabled={draft.saving} value={scope} onChange={setScopeRaw} options={scopes.map((s) => ({ value: s, label: SCOPE_LABEL[s] }))} />
          {file && <span className="min-w-0 truncate font-mono text-[11.5px] text-fg-faint">{file.path.replace(/^\/Users\/[^/]+/, "~")}</span>}
        </div>
        {file?.readOnly && (
          <Notice icon={<Lock />}>Set by your organization. It can be viewed but not changed.</Notice>
        )}
        {file?.parseError && <Notice tone="warn">This file isn&apos;t valid TOML ({file.parseError}). Correct it before starting Codex.</Notice>}
        <CodeEditor language="text" ariaLabel={`${SCOPE_LABEL[scope]} settings`} value={current} readOnly={!file || file.readOnly} onChange={setText} minHeight={220} onSave={() => void save()} />
        {!file?.readOnly && (
          <div className="mt-3 flex flex-wrap items-center gap-2">
            <Button variant="primary" size="sm" disabled={!dirty || !file} loading={draft.saving} onClick={() => save()}>
              Save file
            </Button>
            <Button variant="ghost" size="sm" disabled={!dirty || draft.saving} onClick={draft.discard}>
              Discard
            </Button>
            {dirty && <span className="text-[12px] text-fg-muted">{draft.changed ? "File changed on disk" : "Unsaved edits"}</span>}
          </div>
        )}
      </div>
      <ConfirmDialog
        open={conflict?.scope === scope}
        onOpenChange={(open) => { if (!open) setConflict(null); }}
        title="This file changed on disk"
        description="It was saved by something else (often Codex itself) after you opened it. Replace it with your version, or cancel and load the new version."
        confirmLabel="Replace with mine"
        danger
        onConfirm={() => { if (conflict?.scope === scope) return save(conflict.hash); }}
      />
    </Section>
  );
}

function Effective({ project }: { project: string | null }) {
  const { data } = useSettings(project);
  const [open, setOpen] = useState(false);
  const cli = data?.cli as CliSettings | undefined;
  if (!cli?.effective) return null;
  const keys = Object.keys(cli.effective).sort();
  const sourceOf = (k: string) => [...(cli.sources ?? [])].reverse().find((s) => k in (s.settings ?? {}))?.source ?? null;
  return (
    <Section
      title="What Codex uses"
      description="The merged result of every settings file, and where each value comes from."
      actions={
        <Button variant="ghost" size="sm" onClick={() => setOpen(true)}>
          View as JSON
        </Button>
      }
      flush
    >
      <ul className="max-h-72 divide-y divide-line overflow-y-auto">
        {keys.map((k) => (
          <li key={k} className="flex items-center justify-between gap-3 px-4 py-2 text-[13px]">
            <span className="font-mono text-[12.5px]">{k}</span>
            <SourceChip source={sourceOf(k)} prefix="" />
          </li>
        ))}
      </ul>
      <Dialog open={open} onOpenChange={setOpen} title="Effective settings" className="max-w-3xl">
        <CodeEditor language="json" ariaLabel="Effective settings" value={JSON.stringify(cli.effective, null, 2)} readOnly minHeight={300} />
      </Dialog>
    </Section>
  );
}

// ---------- maintenance ----------

function Doctor() {
  const { data: doctor, isLoading, error, refetch, isFetching } = useDoctor();
  const runner = useJobRunner();
  const [term, setTerm] = useState<{ info: PtyInfo; title: string } | null>(null);
  const [picking, setPicking] = useState(false);
  const [starting, setStarting] = useState(false);

  const openTerminal = async (body: Record<string, unknown>, title: string) => {
    if (term || starting) return;
    setStarting(true);
    try {
      const info = await api.post<PtyInfo>("/api/terminals", { cols: 110, rows: 30, ...body });
      setTerm({ info, title });
    } catch (e) {
      toast.error("Couldn't open a terminal", errorMessage(e));
    } finally {
      setStarting(false);
    }
  };

  const fix = async (kind: string | null) => {
    if (kind === "agy-login" || (kind === "login" && doctor?.cli.found === false))
      await openTerminal({ kind: "agy_login" }, "Sign in to Antigravity");
    else if (kind === "login") await openTerminal({ kind: "login" }, "Sign in to Codex");
    else if (kind === "reload-env") {
      try {
        await api.post("/api/system/reload-env");
      } catch (e) {
        toast.error("Couldn’t reload the environment", errorMessage(e));
        return;
      }
      void refetch();
    } else if (kind === "tailscale") window.open("https://tailscale.com/download/mac", "_blank", "noopener,noreferrer");
  };

  return (
    <Section
      title="Health"
      actions={
        <>
          <Button variant="ghost" size="sm" loading={isFetching} onClick={() => refetch()}>
            Re-check
          </Button>
          <Button variant="ghost" size="sm" onClick={() => runner.run("Couldn't run the doctor", () => api.post<{ job: JobInfo }>("/api/control/cli/doctor"))}>
            Run diagnostics
          </Button>
        </>
      }
    >
      {runner.job && (
        <div className="pt-3">
          <JobProgress job={runner.job} />
        </div>
      )}
      {isLoading && <SkeletonRows rows={3} />}
      {error && <ErrorBox title="Health check unavailable" error={error} retry={() => refetch()} />}
      {doctor?.checks.map((c) => (
        <Row
          key={c.id}
          title={c.title}
          description={
            <span className="flex items-start gap-1.5">
              {c.ok ? <Check className="mt-0.5 size-3.5 shrink-0 text-ok" aria-label="OK" /> : <CircleAlert className="mt-0.5 size-3.5 shrink-0 text-warn" aria-label="Needs attention" />}
              {c.detail}
            </span>
          }
        >
          {!c.ok && c.fix === "install" ? <InstallGuides /> : !c.ok && c.fix && (
            <Button size="sm" disabled={starting} onClick={() => fix(c.fix)}>
              {c.fix === "agy-login" || (c.fix === "login" && !doctor?.cli.found) ? "Sign in to Antigravity" : c.fix === "login" ? "Sign in" : c.fix === "reload-env" ? "Reload" : c.fix === "tailscale" ? "Get Tailscale" : "Learn how"}
            </Button>
          )}
        </Row>
      ))}
      <Row title="Codex in a terminal" description="The full command-line app, for anything not here yet.">
        <Button size="sm" disabled={starting || doctor?.cli.found === false} onClick={() => setPicking(true)}>
          <TerminalSquare className="size-3.5" aria-hidden /> Open in a folder…
        </Button>
      </Row>
      <FolderPicker terminal open={picking} onOpenChange={setPicking} onPick={(cwd) => openTerminal({ kind: "codex", session_id: null, cwd }, `codex · ${cwd.split("/").pop()}`)} />
      {term && (
        <TerminalDialog key={term.info.id} ptyId={term.info.id} title={term.title}
          onClose={() => setTerm((current) => current?.info.id === term.info.id ? null : current)} />
      )}
    </Section>
  );
}

function About() {
  const { data: me } = useMe();
  const { data: doctor } = useDoctor();
  return (
    <Section title="About">
      <Row title="ExUI" description={`Version ${me?.version ?? "?"} · build ${me?.buildId ?? "?"}`} />
      <Row title="Codex" description={doctor?.cli.version ? `${doctor.cli.version} at ${doctor.cli.path}` : "Not found"} />
      <Row
        title="Command line"
        description={
          <>
            Run <code className="rounded bg-subtle px-1 font-mono text-[12px]">exui --help</code> for open, approve, status, stop and install-agent.
          </>
        }
      />
      <Row title="Your data" description="ExUI changes Codex's settings files only when you save here, and keeps the previous version for Undo. Its own data lives in ~/Library/Application Support/ExUI; logs in ~/Library/Logs/ExUI." />
    </Section>
  );
}

export default function Advanced({ project }: SectionProps) {
  const ed = useSettingsEditor(project);
  // When a health check fails, Doctor comes first: that's what brought you here.
  const { data: doctor } = useDoctor();
  const unhealthy = !!doctor?.checks.some((c) => !c.ok);
  return (
    <>
      <PageHeader title="Advanced" description="Shell variables, TOML configuration, updates and health checks." />
      {unhealthy && <Doctor />}
      <ExuiUpdates />
      <CodexUpdates />
      <WriteTargetPicker project={project} scope={ed.target} onChange={ed.setTarget} />
      {ed.isLoading ? (
        <SkeletonRows rows={5} />
      ) : ed.error ? (
        <ErrorBox error={ed.error} retry={ed.refetch} />
      ) : (
        <Environment key={JSON.stringify([project, ed.target])} ed={ed} />
      )}
      <RawEditor key={JSON.stringify(["raw", project])} project={project} />
      <Effective project={project} />
      {!unhealthy && <Doctor />}
      {project && <ProjectArchive key={JSON.stringify(["archive", project])} project={project} />}
      <About />
      <p className="px-1 text-[12px] text-fg-faint">
        <Badge>Tip</Badge> Use History to review and restore earlier settings.
      </p>
    </>
  );
}
