"use client";

import { useQueryClient } from "@tanstack/react-query";
import { Check, CircleAlert, History, Lock, TerminalSquare } from "lucide-react";
import { useMemo, useState } from "react";
import { CodeEditor } from "@/components/control/code-editor";
import { Badge, ConfirmDialog, ErrorBox, KeyValueEditor, Notice, PageHeader, Row, Section, Segmented, SkeletonRows, SourceChip, type KeyValue } from "@/components/control/kit";
import { Button, Dialog, Menu } from "@/components/ui";
import { FolderPicker } from "@/features/folders/folder-picker";
import { TerminalView } from "@/features/terminal/terminal-panel";
import { ApiError, api } from "@/lib/api";
import { fetchSettingsVersion, settingsFile, useSettings, useSettingsHistory, useSettingsReplace, type CliSettings } from "@/lib/control/queries";
import { timeAgo } from "@/lib/format";
import { useCan } from "@/lib/store";
import { useDoctor, useMe } from "@/lib/queries";
import { errorMessage, toast } from "@/lib/toast";
import type { JobInfo, PtyInfo, Scope } from "@/lib/types";
import { pointer, useSettingsEditor, useSyncedState, WriteTargetPicker, type SettingsEditor } from "@/features/control/common";
import { ProjectArchive } from "@/features/control/archive";
import { ExuiUpdates } from "@/features/control/exui-updates";
import { JobProgress, useJobRunner } from "@/features/control/jobs";
import type { SectionProps } from "@/features/control/shell";

// ---------- environment ----------

function Environment({ ed }: { ed: SettingsEditor }) {
  // Keyed on the JSON so a re-render with the same file content doesn't reset the editor.
  const ownJson = JSON.stringify(ed.own<Record<string, string>>(["shell_environment_policy", "set"]) ?? {});
  const own = useMemo(() => JSON.parse(ownJson) as Record<string, string>, [ownJson]);
  const initial = useMemo(() => Object.entries(own).map(([key, value]) => ({ key, value, masked: true })), [own]);
  const [rows, setRows] = useSyncedState<KeyValue[]>(initial);
  const [saving, setSaving] = useState(false);
  const toObject = (list: KeyValue[]) => Object.fromEntries(list.filter((r) => r.key.trim()).map((r) => [r.key.trim(), r.masked ? (own[r.key] ?? "") : r.value]));
  const dirty = JSON.stringify(toObject(rows)) !== JSON.stringify(own);
  const inherited = Object.keys(ed.get<Record<string, string>>(["shell_environment_policy", "set"]) ?? {}).filter((k) => !(k in own));
  return (
    <Section title="Environment variables" description="Codex adds these variables when launching shell commands. Use the credentials manager for secrets.">
      <div className="py-3">
        <KeyValueEditor entries={rows} onChange={setRows} onReveal={async (key) => own[key] ?? null} />
        {inherited.length > 0 && <p className="mt-2 text-[12px] text-fg-faint">Also set elsewhere: {inherited.join(", ")}</p>}
        {dirty && (
          <div className="mt-3 flex gap-2">
            <Button
              variant="primary"
              size="sm"
              loading={saving}
              onClick={async () => {
                setSaving(true);
                const env = toObject(rows);
                await ed.ops([Object.keys(env).length ? { op: "set", path: pointer(["shell_environment_policy", "set"]), value: env } : { op: "remove", path: pointer(["shell_environment_policy", "set"]) }], "Environment saved").catch(() => {});
                setSaving(false);
              }}
            >
              Save variables
            </Button>
            <Button variant="ghost" size="sm" onClick={() => setRows(initial)}>
              Discard
            </Button>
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
  const replace = useSettingsReplace(project);
  const [scope, setScopeRaw] = useState<Scope>(project ? "project" : "user");
  const file = settingsFile(data, scope);
  const [draft, setDraft] = useState<{ text: string; hash: string } | null>(null);
  const setText = (text: string | null) => setDraft((prev) => text === null || text === file?.content ? null : { text, hash: prev?.hash ?? file?.hash ?? "" });
  const [conflict, setConflict] = useState(false);
  const [historyOpen, setHistoryOpen] = useState(false);
  const canConfigure = useCan("configure");
  const history = useSettingsHistory(scope, project, canConfigure && historyOpen);
  const scopes = (data?.files ?? []).map((f) => f.scope);
  const current = draft?.text ?? file?.content ?? "";
  const dirty = !!draft && draft.text !== file?.content;

  const setScope = (s: Scope) => {
    setScopeRaw(s);
    setText(null);
  };

  const save = async (baseHash: string) => {
    try {
      const saved = await replace.mutateAsync({ scope, baseHash, content: current });
      setText(null);
      toast.success("Settings saved", { description: saved.validated ? "Codex checked them." : "Saved; Codex couldn't check them right now." });
    } catch (e) {
      if (e instanceof ApiError && e.status === 409) setConflict(true);
      else toast.error("Couldn't save", errorMessage(e));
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
                    setText(r.content);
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
          <Segmented label="File" disabled={dirty} value={scope} onChange={setScope} options={scopes.map((s) => ({ value: s, label: SCOPE_LABEL[s] }))} />
          {file && <span className="min-w-0 truncate font-mono text-[11.5px] text-fg-faint">{file.path.replace(/^\/Users\/[^/]+/, "~")}</span>}
        </div>
        {file?.readOnly && (
          <Notice icon={<Lock />}>Set by your organization. It can be viewed but not changed.</Notice>
        )}
        {file?.parseError && <Notice tone="warn">This file isn&apos;t valid TOML ({file.parseError}). Correct it before starting Codex.</Notice>}
        <CodeEditor language="text" ariaLabel={`${SCOPE_LABEL[scope]} settings`} value={current} readOnly={!!file?.readOnly} onChange={setText} minHeight={220} onSave={() => dirty && !file?.readOnly && !replace.isPending && void save(draft?.hash ?? "")} />
        {!file?.readOnly && (
          <div className="mt-3 flex flex-wrap items-center gap-2">
            <Button variant="primary" size="sm" disabled={!dirty || !file} loading={replace.isPending} onClick={() => save(draft?.hash ?? "")}>
              Save file
            </Button>
            <Button variant="ghost" size="sm" disabled={!dirty} onClick={() => setText(null)}>
              Discard
            </Button>
          </div>
        )}
      </div>
      <ConfirmDialog
        open={conflict}
        onOpenChange={setConflict}
        title="This file changed on disk"
        description="It was saved by something else (often Codex itself) after you opened it. Replace it with your version, or cancel and load the new version."
        confirmLabel="Replace with mine"
        danger
        onConfirm={async () => {
          const fresh = await refetch();
          const latest = settingsFile(fresh.data, scope);
          if (fresh.isSuccess && latest) await save(latest.hash);
          else toast.error("Couldn’t refresh the file. No changes were saved.");
        }}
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
  const qc = useQueryClient();
  const { data: doctor, isLoading, refetch, isFetching } = useDoctor();
  const runner = useJobRunner();
  const [term, setTerm] = useState<{ info: PtyInfo; title: string } | null>(null);
  const [picking, setPicking] = useState(false);

  const openTerminal = async (body: Record<string, unknown>, title: string) => {
    try {
      const info = await api.post<PtyInfo>("/api/terminals", { cols: 110, rows: 30, ...body });
      setTerm({ info, title });
    } catch (e) {
      toast.error("Couldn't open a terminal", errorMessage(e));
    }
  };

  const fix = async (kind: string | null) => {
    if (kind === "login") await openTerminal({ kind: "login" }, "Sign in to Codex");
    else if (kind === "reload-env") {
      await api.post("/api/system/reload-env").catch(() => {});
      void refetch();
    } else if (kind === "install") window.open("https://developers.openai.com/codex/cli/", "_blank", "noopener,noreferrer");
    else if (kind === "tailscale") window.open("https://tailscale.com/download/mac", "_blank", "noopener,noreferrer");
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
          {!c.ok && c.fix && (
            <Button size="sm" onClick={() => fix(c.fix)}>
              {c.fix === "login" ? "Sign in" : c.fix === "reload-env" ? "Reload" : c.fix === "install" ? "How to install" : c.fix === "tailscale" ? "Get Tailscale" : "Learn how"}
            </Button>
          )}
        </Row>
      ))}
      <Row title="Codex in a terminal" description="The full command-line app, for anything not here yet.">
        <Button size="sm" onClick={() => setPicking(true)}>
          <TerminalSquare className="size-3.5" aria-hidden /> Open in a folder…
        </Button>
      </Row>
      <FolderPicker open={picking} onOpenChange={setPicking} onPick={(cwd) => openTerminal({ kind: "codex", session_id: null, cwd }, `codex · ${cwd.split("/").pop()}`)} />
      <Dialog
        open={!!term}
        onOpenChange={(o) => {
          if (!o && term) {
            api.del(`/api/terminals/${term.info.id}`).catch(() => {});
            setTerm(null);
            void qc.invalidateQueries({ queryKey: ["doctor"] });
            void qc.invalidateQueries({ queryKey: ["control"] });
          }
        }}
        title={term?.title ?? ""}
        size="fill"
        className="max-w-4xl"
      >
        {term && (
          <div className="min-h-0 flex-1 overflow-hidden rounded-well border border-well-edge">
            <TerminalView ptyId={term.info.id} onExit={() => void qc.invalidateQueries({ queryKey: ["doctor"] })} />
          </div>
        )}
      </Dialog>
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
        <Environment ed={ed} />
      )}
      <RawEditor key={project ?? ""} project={project} />
      <Effective project={project} />
      {!unhealthy && <Doctor />}
      {project && <ProjectArchive key={project} project={project} />}
      <About />
      <p className="px-1 text-[12px] text-fg-faint">
        <Badge>Tip</Badge> Use History to review and restore earlier settings.
      </p>
    </>
  );
}
