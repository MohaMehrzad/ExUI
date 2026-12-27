"use client";

import { useQueryClient } from "@tanstack/react-query";
import { Plus, Webhook } from "lucide-react";
import { useState } from "react";
import { ErrorBox, Field, ListRow, Notice, PageHeader, Section, Select, SkeletonRows, TextInput } from "@/components/control/kit";
import { Button, Dialog } from "@/components/ui";
import { saveResource, useHooks, useResource, useResources } from "@/lib/control/queries";
import { errorMessage, toast } from "@/lib/toast";
import { ResourceSection } from "@/features/control/files";
import { HOOKS } from "@/features/control/kinds";
import { useControlNav } from "@/features/control/nav";
import type { SectionProps } from "@/features/control/shell";

const EVENTS = ["SessionStart", "UserPromptSubmit", "PreModelRequest", "PostModelRequest", "PreToolUse", "PermissionRequest", "PostToolUse", "PreCompact", "PostCompact", "SubagentStart", "SubagentStop", "Stop", "Interrupt", "SessionEnd"];

function NewHook({ project, close }: { project: string | null; close(): void }) {
  const qc = useQueryClient();
  const files = useResources("hooks", project);
  const [source, setSource] = useState(project ? "project" : "user");
  const path = files.data?.items.find((it) => it.source === source && !it.readOnly)?.path;
  const file = useResource(path ?? null);
  const [event, setEvent] = useState("PreToolUse");
  const [command, setCommand] = useState("");
  const [matcher, setMatcher] = useState("");
  const [timeout, setTimeoutValue] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const allowMatcher = ["SessionStart", "PreToolUse", "PostToolUse", "PermissionRequest", "SubagentStart", "SubagentStop"].includes(event);
  const save = async () => {
    if (!path || !file.data || !command.trim() || busy) return;
    setBusy(true);
    setError("");
    try {
      const data = JSON.parse(file.data.content.trim() || "{}");
      if (!data || typeof data !== "object" || Array.isArray(data)) throw new Error("Edit the invalid hooks file first.");
      if (data.hooks === undefined) data.hooks = {};
      if (!data.hooks || typeof data.hooks !== "object" || Array.isArray(data.hooks)) throw new Error("The hooks field must be an object.");
      if (data.hooks[event] === undefined) data.hooks[event] = [];
      if (!Array.isArray(data.hooks[event])) throw new Error(`${event} must be a list.`);
      data.hooks[event].push({
        ...(allowMatcher && matcher.trim() ? { matcher: matcher.trim() } : {}),
        hooks: [{ type: "command", command: command.trim(), ...(timeout ? { timeout: Number(timeout) } : {}) }],
      });
      await saveResource(qc, path, file.data.hash, JSON.stringify(data, null, 2) + "\n", project);
      await qc.invalidateQueries({ queryKey: ["control", "hooks"] });
      toast.success("Hook added", { description: "Review hook trust in Codex before use." });
      close();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog open onOpenChange={(o) => !o && close()} title="Add a hook" description="Run a command when a selected event occurs.">
      <form onSubmit={(e) => { e.preventDefault(); void save(); }}>
        {project && <Field label="Save in" htmlFor="hook-source"><Select id="hook-source" value={source} onChange={(e) => setSource(e.target.value)}><option value="user">All projects</option><option value="project">This project</option></Select></Field>}
        <Field label="When" htmlFor="hook-event">
          <Select id="hook-event" value={event} onChange={(e) => setEvent(e.target.value)}>{EVENTS.map((name) => <option key={name}>{name}</option>)}</Select>
        </Field>
        {allowMatcher && <Field label="Matcher" htmlFor="hook-match" hint="Leave blank to match every occurrence.">
          <TextInput id="hook-match" value={matcher} onChange={(e) => setMatcher(e.target.value)} />
        </Field>}
        <Field label="Command" htmlFor="hook-command" hint="The command receives event data on standard input.">
          <TextInput id="hook-command" value={command} onChange={(e) => setCommand(e.target.value)} required />
        </Field>
        <Field label="Timeout in seconds" htmlFor="hook-timeout"><TextInput type="number" min={1} max={86400} id="hook-timeout" value={timeout} onChange={(e) => setTimeoutValue(e.target.value)} /></Field>
        <Notice tone="warn">Hooks run on your Mac with your permissions. Only add commands you trust.</Notice>
        {files.error || file.error || error || (!files.isLoading && !path) ? <p role="alert" className="mb-2 text-sm text-danger">{error || (files.error ?? file.error)?.message || "No writable hooks file in this scope."}</p> : null}
        <div className="mt-2 flex justify-end gap-2">
          <Button type="button" variant="ghost" onClick={close}>Cancel</Button>
          <Button type="submit" variant="primary" loading={busy} disabled={!file.data || !command.trim()}>Add hook</Button>
        </div>
      </form>
    </Dialog>
  );
}

export default function Hooks({ project }: SectionProps) {
  const { params } = useControlNav();
  const { data, isLoading, error, refetch } = useHooks(project);
  const [adding, setAdding] = useState(false);
  const editing = !!params.get("item");
  return (
    <>
      {!editing && <>
        <PageHeader title="Hooks" description="Run commands when Codex starts a session, uses tools or finishes a turn." actions={
          <Button variant="primary" size="sm" onClick={() => setAdding(true)}><Plus className="size-3.5" /> Add hook</Button>
        } />
        {error ? <ErrorBox error={error} retry={refetch} /> : isLoading ? <SkeletonRows rows={2} /> : !!data?.hooks?.length && (
          <Section title="Configured hooks" flush>
            {data.hooks.map((hook, i) => <ListRow key={i} title={[hook.event, hook.matcher].filter(Boolean).join(" · ")} description={hook.displayText ?? hook.commandText ?? hook.type} />)}
          </Section>
        )}
      </>}
      <ResourceSection config={HOOKS} project={project} title="Hook files" heading="Hook files" emptyIcon={<Webhook />} emptyText="No hook files available." description={editing ? undefined : "Edit or remove hooks in hooks.json. Inline hooks in config.toml are available in Advanced."} />
      {adding && <NewHook project={project} close={() => setAdding(false)} />}
    </>
  );
}
