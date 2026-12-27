"use client";

import { useQueryClient } from "@tanstack/react-query";
import { Plus, ShieldCheck } from "lucide-react";
import { useState } from "react";
import { ErrorBox, Field, Notice, PageHeader, Row, Section, Segmented, SkeletonRows, TagInput, TextInput } from "@/components/control/kit";
import { Button, Dialog } from "@/components/ui";
import { api } from "@/lib/api";
import { prefixRule, type Decision } from "@/lib/codex-resources";
import { saveResource } from "@/lib/control/queries";
import { slugify } from "@/lib/frontmatter";
import { errorMessage, toast } from "@/lib/toast";
import type { ResourceContent, Scope } from "@/lib/types";
import { useSettingsEditor, WriteTargetPicker, type SettingsEditor } from "@/features/control/common";
import { ResourceSection } from "@/features/control/files";
import { RULE } from "@/features/control/kinds";
import { useControlNav } from "@/features/control/nav";
import { SettingSelect } from "./models";
import type { SectionProps } from "@/features/control/shell";

function RuleBuilder({ project, target }: { project: string | null; target: Scope }) {
  const qc = useQueryClient();
  const [open, setOpen] = useState(false);
  const [command, setCommand] = useState("");
  const [decision, setDecision] = useState<Decision>("prompt");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const rule = prefixRule(command, decision);
  const name = slugify(command);
  const submit = async () => {
    if (!rule || !name || busy) return;
    setBusy(true);
    setError("");
    try {
      const saved = await api.post<ResourceContent>("/api/control/resources", {
        kind: "rule", name, content: rule, source: target, project: target === "project" ? project : null,
      });
      await qc.invalidateQueries({ queryKey: ["control"] });
      toast.success("Rule added", {
        action: {
          label: "Undo",
          run: async () => {
            try {
              await saveResource(qc, saved.path, saved.hash, "# No active rules.\n", project);
              toast.info("Rule removed");
            } catch (e) {
              toast.error("Couldn't undo", errorMessage(e));
            }
          },
        },
      });
      setOpen(false);
      setCommand("");
      setDecision("prompt");
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <>
      <Button size="sm" variant="primary" onClick={() => { setError(""); setOpen(true); }}><Plus className="size-3.5" /> Add rule</Button>
      <Dialog open={open} onOpenChange={setOpen} title="Add a permission rule" description="Match a command and every command beginning with the same arguments, outside the sandbox.">
        <form onSubmit={(e) => { e.preventDefault(); void submit(); }}>
          <Field label="Command" htmlFor="rule-command" hint="Enter a literal prefix such as git status. Use the file editor for quoted arguments and complex patterns.">
            <TextInput id="rule-command" value={command} onChange={(e) => setCommand(e.target.value)} autoFocus placeholder="git status" />
          </Field>
          <Field label="Decision">
            <Segmented label="Decision" value={decision} onChange={setDecision} options={[{ value: "prompt", label: "Ask" }, { value: "allow", label: "Allow" }, { value: "forbidden", label: "Deny" }]} />
          </Field>
          {decision === "allow" && <Notice tone="warn">This allows matching commands to run outside the sandbox without asking again. Check every argument carefully.</Notice>}
          {rule && name ? (
            <div className="my-3 rounded-lg bg-subtle p-3 text-xs">
              <div className="mb-2 text-fg-muted">{target === "project" ? "This project" : "All projects"} · {name}.rules</div>
              <code className="break-all">{rule}</code>
            </div>
          ) : command && <p role="alert" className="text-sm text-danger">Use a command name and plain arguments.</p>}
          {error && <p role="alert" className="text-sm text-danger">{error}</p>}
          <div className="mt-4 flex justify-end gap-2">
            <Button type="button" variant="ghost" onClick={() => setOpen(false)}>Cancel</Button>
            <Button type="submit" variant="primary" loading={busy} disabled={!rule || !name}>Add rule</Button>
          </div>
        </form>
      </Dialog>
    </>
  );
}

function Access({ ed }: { ed: SettingsEditor }) {
  const roots = ["sandbox_workspace_write", "writable_roots"];
  const network = ["sandbox_workspace_write", "network_access"];
  const configured = ed.own<boolean>(network);
  const active = ed.get<boolean>(network);
  const networkNote = typeof active === "boolean" && configured !== active
    ? ` Network access is ${active ? "on" : "off"} ${ed.project ? "for this project" : "in Codex"}.` : "";
  return (
    <>
      <Section title="Codex defaults" description="The terminal uses these settings. ExUI chat uses the mode you select in the message box for each session.">
        <SettingSelect ed={ed} name="sandbox_mode" label="Sandbox" choices={{ "read-only": "Read-only", "workspace-write": "Workspace write", "danger-full-access": "Full access" }} description="Full access removes sandbox restrictions for files and commands." />
        <SettingSelect ed={ed} name="approval_policy" label="Ask for approval" choices={{ untrusted: "Untrusted commands", "on-request": "When requested", never: "Never" }} description="With Never, Codex can’t ask for extra access. Combining Never and Full access lets commands run without sandbox restrictions or approval prompts." />
      </Section>
      <Section title="Workspace write">
        <Row title="Network access" description={"Let sandboxed commands connect to the network." + networkNote} source={ed.chip(network)}>
          <Segmented label="Network access"
            value={configured === true ? "on" : configured === false ? "off" : "inherit"}
            options={[{ value: "inherit", label: ed.target === "project" ? "Inherit" : "Default" }, { value: "off", label: "Off" }, { value: "on", label: "On" }]}
            disabled={ed.locked(network) || ed.saving}
            onChange={(v) => v === "inherit" ? ed.remove(network, "Network access reset") : ed.set(network, v === "on", "Network access saved")}
          />
        </Row>
        <Row title="Additional writable folders" stack description="Use absolute paths. These folders are writable in addition to the project." source={ed.chip(roots)}>
          <TagInput label="Additional writable folders" values={ed.own<string[]>(roots) ?? []} placeholder="/path/to/shared" onChange={(paths) => {
            if (paths.some((path) => !path.startsWith("/"))) return toast.error("Enter an absolute path");
            if (paths.length) ed.set(roots, paths, "Folders saved");
            else ed.remove(roots, "Folders reset");
          }} />
        </Row>
      </Section>
    </>
  );
}

export default function Permissions({ project }: SectionProps) {
  const ed = useSettingsEditor(project);
  const { params } = useControlNav();
  const editing = !!params.get("item");
  return (
    <>
      {!editing && <>
        <PageHeader title="Permissions" description="Choose sandbox boundaries, approval behavior and command rules." />
        <WriteTargetPicker project={project} scope={ed.target} onChange={ed.setTarget} />
        {ed.error ? <ErrorBox error={ed.error} retry={ed.refetch} /> : ed.isLoading ? <SkeletonRows rows={5} /> : <Access ed={ed} />}
        <div className="mb-3 flex items-center justify-between px-1">
          <h2 className="text-[13px] font-semibold">Command rules</h2>
          <RuleBuilder project={project} target={ed.target} />
        </div>
      </>}
      <ResourceSection config={{ ...RULE, creatable: false }} project={project} title="Rules" emptyIcon={<ShieldCheck />} emptyText="Add a rule to allow, prompt or deny commands outside the sandbox." />
    </>
  );
}
