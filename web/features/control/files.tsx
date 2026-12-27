"use client";

// Agent, skill, rule, hook and memory files use different formats. This module lists
// them by where they live and edits them with a form (frontmatter fields + instructions) or as the
// raw file. Saves are compare-and-swap; nothing is ever overwritten blind.

import { useQueryClient } from "@tanstack/react-query";
import clsx from "clsx";
import { ChevronLeft, Copy, History, Lock, Plus, Trash2 } from "lucide-react";
import { useMemo, useState, type ReactNode } from "react";
import { useCopyValue } from "@/components/copy-value";
import { CodeEditor } from "@/components/control/code-editor";
import {
  Badge,
  ConfirmDialog,
  ErrorBox,
  Field,
  ListRow,
  Notice,
  Section,
  Segmented,
  Select,
  SkeletonRows,
  TagInput,
  TextArea,
  TextInput,
  Toggle,
  sourceLabel,
} from "@/components/control/kit";
import { Button, Dialog, EmptyState, Menu } from "@/components/ui";
import { effortsFor, modelFor } from "@/lib/codex";
import { agentFields, setAgentField } from "@/lib/codex-resources";
import { ApiError, api, qs } from "@/lib/api";
import { useControlDraft } from "@/lib/control/draft";
import { saveResource, useModels, useResource, useResources } from "@/lib/control/queries";
import { getField, getList, getString, parseMarkdown, serializeMarkdown, setBody, setFields, slugify } from "@/lib/frontmatter";
import { timeAgo } from "@/lib/format";
import { useCan } from "@/lib/store";
import { errorMessage, toast } from "@/lib/toast";
import type { HistoryEntry, ResourceContent, ResourceItem, ResourceKind, ResourceSource } from "@/lib/types";
import { useControlNav } from "@/features/control/nav";

// ---------- field specs ----------

export type FieldSpec =
  | { key: string; label: string; type: "text"; placeholder?: string; help?: string; mono?: boolean }
  | { key: string; label: string; type: "textarea"; placeholder?: string; help?: string }
  | { key: string; label: string; type: "list"; placeholder?: string; help?: string; suggestions?: string[]; mono?: boolean }
  | { key: string; label: string; type: "select"; options: { value: string; label: string }[]; help?: string }
  | { key: string; label: string; type: "bool"; help?: string; /** value when the key is absent */ defaultValue: boolean };


export interface KindConfig {
  kind: ResourceKind;
  noun: string;
  /** Main fields, always visible. */
  fields: FieldSpec[];
  /** Behind "More options". */
  advanced?: FieldSpec[];
  bodyLabel: string;
  bodyHelp?: string;
  template(name: string, description: string): string;
  /** Has a name/description dialog on create (memory files don't). */
  creatable: boolean;
}

// ---------- list ----------

const SOURCE_ORDER: ResourceSource[] = ["project", "local", "user", "synced", "plugin", "managed"];

const GROUP_LABEL: Record<ResourceSource, string> = {
  project: "This project",
  local: "This project · only me",
  user: "All projects",
  synced: "Synced from ChatGPT",
  plugin: "From plugins",
  managed: "Organization",
};

export function groupBySource(items: ResourceItem[]) {
  const groups = new Map<ResourceSource, ResourceItem[]>();
  for (const it of items) {
    const list = groups.get(it.source) ?? [];
    list.push(it);
    groups.set(it.source, list);
  }
  return SOURCE_ORDER.filter((s) => groups.has(s)).map((s) => ({ source: s, items: groups.get(s) ?? [] }));
}

function sourceBadge(item: ResourceItem): ReactNode {
  if (item.plugin) return <Badge>plugin {item.plugin.split("@")[0]}</Badge>;
  if (item.readOnly)
    return (
      <Badge>
        <Lock className="size-3" aria-hidden /> read-only
      </Badge>
    );
  return null;
}

export function ResourceSection({
  config,
  project,
  title,
  description,
  extraGroups,
  emptyIcon,
  emptyText,
  heading,
  creating: creatingProp,
  onCreatingChange,
}: {
  config: KindConfig;
  project: string | null;
  title: string;
  description?: ReactNode;
  /** Section heading shown on the same row as the New button. */
  heading?: ReactNode;
  /** Controlled create dialog (the parent shows the New button, e.g. in the page header). */
  creating?: boolean;
  onCreatingChange?(open: boolean): void;
  /** Read-only groups provided by the CLI (built-in agents, bundled skills…). */
  extraGroups?: { label: string; items: { name: string; description?: string | null }[] }[];
  emptyIcon?: ReactNode;
  emptyText: ReactNode;
}) {
  const { params, go, section } = useControlNav();
  const openPath = params.get("item");
  const { data, isLoading, error, refetch } = useResources(config.kind, project);
  const [creatingLocal, setCreatingLocal] = useState(false);
  const controlled = creatingProp !== undefined;
  const creating = controlled ? creatingProp : creatingLocal;
  const setCreating = (o: boolean) => (controlled ? onCreatingChange?.(o) : setCreatingLocal(o));
  const [query, setQuery] = useState("");
  const items = useMemo(() => {
    const q = query.trim().toLowerCase();
    return (data?.items ?? []).filter((i) => !q || i.name.toLowerCase().includes(q) || (i.description ?? "").toLowerCase().includes(q));
  }, [data, query]);
  const open = (path: string | null) => {
    if (!section) return;
    // Keep the page's own params (e.g. the Skills/Commands tab), swap the open item.
    const extra: Record<string, string> = {};
    params.forEach((v, k) => {
      if (!["section", "project", "item"].includes(k)) extra[k] = v;
    });
    if (path) extra.item = path;
    go(section, { extra });
  };

  if (openPath) return <ResourceEditor project={project} key={openPath} config={config} path={openPath} onBack={() => open(null)} />;

  const groups = groupBySource(items);
  const total = (data?.items.length ?? 0) + (extraGroups ?? []).reduce((n, g) => n + g.items.length, 0);
  return (
    <>
      {(heading || total > 6 || (config.creatable && !controlled)) && (
        <div className="mb-3 flex flex-wrap items-center gap-2 px-1">
          {heading && <h2 className="text-[13px] font-semibold">{heading}</h2>}
          {total > 6 && <TextInput value={query} onChange={(e) => setQuery(e.target.value)} placeholder={`Search ${title.toLowerCase()}`} aria-label={`Search ${title}`} className="!h-8 max-w-xs flex-1" />}
          <div className="flex-1" />
          {config.creatable && !controlled && (
            <Button variant="primary" size="sm" onClick={() => setCreating(true)}>
              <Plus className="size-3.5" aria-hidden /> New {config.noun}
            </Button>
          )}
        </div>
      )}
      {description && <div className="-mt-1.5 mb-3 px-1 text-[12.5px] leading-relaxed text-fg-muted">{description}</div>}
      {error ? <ErrorBox error={error} retry={() => refetch()} /> : null}
      {isLoading && (
        <Section flush>
          <SkeletonRows />
        </Section>
      )}
      {!isLoading && !error && total === 0 && (
        <Section flush>
          <EmptyState icon={emptyIcon} title={`No ${title.toLowerCase()} yet`}>
            {emptyText}
          </EmptyState>
        </Section>
      )}
      {groups.map((g) => (
        <Section key={g.source} title={GROUP_LABEL[g.source]} flush>
          {g.items.map((it) => (
            <ListRow
              key={it.path}
              title={it.name}
              description={it.description}
              meta={
                <>
                  {sourceBadge(it)}
                  {it.meta.model && <Badge>{it.meta.model}</Badge>}
                  {!it.exists && <Badge tone="neutral">not created</Badge>}
                </>
              }
              onClick={() => open(it.path)}
            />
          ))}
        </Section>
      ))}
      {(extraGroups ?? [])
        .filter((g) => g.items.length)
        .map((g) => (
          <Section key={g.label} title={g.label} flush>
            {g.items.map((it) => (
              <ListRow key={it.name} title={it.name} description={it.description} meta={<Badge>built-in</Badge>} />
            ))}
          </Section>
        ))}
      <CreateDialog config={config} project={project} open={creating} onOpenChange={setCreating} onCreated={(p) => open(p)} />
    </>
  );
}

// ---------- create ----------

function CreateDialog({
  config,
  project,
  open,
  onOpenChange,
  onCreated,
}: {
  config: KindConfig;
  project: string | null;
  open: boolean;
  onOpenChange(o: boolean): void;
  onCreated(path: string): void;
}) {
  const qc = useQueryClient();
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const [where, setWhere] = useState<"user" | "project">(project ? "project" : "user");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const slug = slugify(name);

  const submit = async () => {
    if (!slug) return setError("Enter a name.");
    setBusy(true);
    setError(null);
    try {
      const saved = await api.post<ResourceContent>("/api/control/resources", {
        kind: config.kind,
        source: where,
        project: where === "project" ? project : null,
        name: slug,
        content: config.template(slug, description.trim()),
      });
      await qc.invalidateQueries({ queryKey: ["control", "resources"] });
      toast.success(`${config.noun[0]?.toUpperCase()}${config.noun.slice(1)} created`);
      onOpenChange(false);
      setName("");
      setDescription("");
      onCreated(saved.path);
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open={open} onOpenChange={onOpenChange} title={`New ${config.noun}`}>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          void submit();
        }}
      >
        <Field label="Name" htmlFor="res-name" hint={slug && slug !== name ? `Saved as ${slug}` : "Lowercase letters, numbers and dashes."}>
          <TextInput id="res-name" autoFocus value={name} onChange={(e) => setName(e.target.value)} placeholder="code-reviewer" />
        </Field>
        <Field label="What is it for?" htmlFor="res-desc" hint="Codex reads this to decide when to use it. Be specific.">
          <TextArea id="res-desc" value={description} onChange={(e) => setDescription(e.target.value)} placeholder="Reviews code for bugs and security issues after changes." />
        </Field>
        {project && (
          <Field label="Available in">
            <Segmented
              label="Available in"
              value={where}
              onChange={setWhere}
              options={[
                { value: "project", label: "This project" },
                { value: "user", label: "All my projects" },
              ]}
            />
          </Field>
        )}
        {error && (
          <p role="alert" className="mb-3 text-[13px] text-danger">
            {error}
          </p>
        )}
        <div className="flex justify-end gap-2">
          <Button type="button" variant="ghost" onClick={() => onOpenChange(false)}>
            Cancel
          </Button>
          <Button type="submit" variant="primary" loading={busy} disabled={!slug}>
            Create
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

// ---------- editor ----------

function FieldInput({ spec, md, onChange, disabled }: { spec: FieldSpec; md: ReturnType<typeof parseMarkdown>; onChange(key: string, value: unknown): void; disabled: boolean }) {
  const id = `fm-${spec.key}`;
  switch (spec.type) {
    case "text":
      return (
        <Field label={spec.label} hint={spec.help} htmlFor={id}>
          <TextInput id={id} value={getString(md, spec.key)} placeholder={spec.placeholder} disabled={disabled} className={clsx(spec.mono && "font-mono text-[12.5px]")} onChange={(e) => onChange(spec.key, e.target.value)} />
        </Field>
      );
    case "textarea":
      return (
        <Field label={spec.label} hint={spec.help} htmlFor={id}>
          <TextArea id={id} value={getString(md, spec.key).replace(/\n$/, "")} placeholder={spec.placeholder} disabled={disabled} onChange={(e) => onChange(spec.key, e.target.value)} />
        </Field>
      );
    case "list":
      return (
        <Field label={spec.label} hint={spec.help}>
          <TagInput label={spec.label} values={getList(md, spec.key)} suggestions={spec.suggestions} placeholder={spec.placeholder} mono={spec.mono} onChange={(v) => onChange(spec.key, v)} />
        </Field>
      );
    case "select":
      return (
        <Field label={spec.label} hint={spec.help} htmlFor={id}>
          <Select id={id} value={getString(md, spec.key)} disabled={disabled} onChange={(e) => onChange(spec.key, e.target.value)}>
            {spec.options.map((o) => (
              <option key={o.value} value={o.value}>
                {o.label}
              </option>
            ))}
            {getString(md, spec.key) && !spec.options.some((o) => o.value === getString(md, spec.key)) && <option value={getString(md, spec.key)}>{getString(md, spec.key)}</option>}
          </Select>
        </Field>
      );
    case "bool": {
      const raw = getField(md, spec.key);
      const checked = raw === undefined || raw === null ? spec.defaultValue : raw === true || raw === "true";
      return (
        <div className="mb-3.5 flex items-start justify-between gap-4">
          <div>
            <label htmlFor={id} className="text-[12.5px] font-medium">
              {spec.label}
            </label>
            {spec.help && <p className="mt-0.5 text-[12px] leading-relaxed text-fg-faint">{spec.help}</p>}
          </div>
          <Toggle id={id} label={spec.label} checked={checked} disabled={disabled} onChange={(v) => onChange(spec.key, v === spec.defaultValue ? undefined : v)} />
        </div>
      );
    }
  }
}

function HistoryMenu({ path, onPick }: { path: string; onPick(content: string): boolean }) {
  const [versions, setVersions] = useState<HistoryEntry[] | null>(null);
  const canConfigure = useCan("configure");
  if (!canConfigure) return null;
  return (
    <Menu.Root
      onOpenChange={async (o) => {
        if (o && !versions) {
          try {
            const r = await api.get<{ versions: HistoryEntry[] }>(`/api/control/resources/history${qs({ path })}`);
            setVersions(r.versions);
          } catch (e) {
            toast.error("Couldn't load file history", errorMessage(e));
          }
        }
      }}
    >
      <Menu.Trigger asChild>
        <Button variant="ghost" size="sm">
          <History className="size-3.5" aria-hidden /> History
        </Button>
      </Menu.Trigger>
      <Menu.Content>
        <Menu.Label>Earlier versions</Menu.Label>
        {versions === null && <Menu.Item disabled>Loading…</Menu.Item>}
        {versions?.length === 0 && <Menu.Item disabled>No earlier versions yet</Menu.Item>}
        {versions?.map((v) => (
          <Menu.Item
            key={v.id}
            onSelect={async () => {
              try {
                const r = await api.get<{ content: string }>(`/api/control/resources/version${qs({ path, id: v.id })}`);
                if (!onPick(r.content)) return toast.info("Kept your newer edits");
                toast.info("Earlier version loaded", { description: "Review it, then Save to restore it." });
              } catch (e) {
                toast.error("Couldn't load the earlier version", errorMessage(e));
              }
            }}
          >
            {timeAgo(v.savedAt)}
          </Menu.Item>
        ))}
      </Menu.Content>
    </Menu.Root>
  );
}

function AgentEffort({ project, model, value, disabled, onChange }: {
  project: string | null;
  model?: string;
  value: string;
  disabled: boolean;
  onChange(value: string): void;
}) {
  const { data, isLoading } = useModels(project);
  const selected = modelFor(data?.models ?? [], model || data?.configuredModel);
  const levels = effortsFor(selected);
  return (
    <Select id="agent-model_reasoning_effort" value={value} disabled={disabled || isLoading} onChange={(e) => onChange(e.target.value)}>
      <option value="">Inherit</option>
      {levels.slice(1).map((level) => <option key={level.value} value={level.value}>{level.label}</option>)}
      {value && !levels.some((level) => level.value === value) && <option value={value} disabled>{value} (current)</option>}
    </Select>
  );
}

type ResourceEditorProps = { project: string | null; config: KindConfig; path: string; onBack?(): void; embedded?: boolean };

function resourceKey({ project, config, path }: ResourceEditorProps) {
  return JSON.stringify(["resource", project, config.kind, path]);
}

function RecoverFile({ draftKey }: { draftKey: string }) {
  const draft = useControlDraft(draftKey, "", "");
  if (!draft.dirty) return null;
  return (
    <div className="space-y-2">
      <p className="text-sm">Your unsaved version is still available to copy.</p>
      <TextArea aria-label="Unsaved file" readOnly value={draft.value} rows={8} />
      <Button size="sm" disabled={draft.saving} onClick={draft.discard}>Discard changes</Button>
    </div>
  );
}

export function ResourceEditor(props: ResourceEditorProps) {
  const { project, config, path, onBack } = props;
  const list = useResources(config.kind, project);
  const item = list.data?.items.find((candidate) => candidate.path === path && candidate.kind === config.kind);
  if (!item) {
    if (list.isFetching || list.isLoading) return <SkeletonRows rows={4} />;
    return (
      <div className="space-y-3">
        <Button variant="ghost" size="sm" onClick={onBack}><ChevronLeft className="size-4" /> Back</Button>
        <ErrorBox error={list.error ?? new Error("This file isn't available under the selected project and section.")} retry={() => list.refetch()} />
        <RecoverFile draftKey={resourceKey(props)} />
      </div>
    );
  }
  return <ScopedResource key={JSON.stringify([project, config.kind, path])} {...props} />;
}

function ScopedResource({ config, path, onBack, embedded, project }: ResourceEditorProps) {
  const qc = useQueryClient();
  const copyPath = useCopyValue("Path", path);
  const { data: file, isLoading, error, refetch } = useResource(path);
  const source = file?.exists ? file.content : config.kind === "hooks" ? config.template("", "") : "";
  const draft = useControlDraft(resourceKey({ project, config, path }), source, file?.hash ?? "");
  const { saving, set: setText, value: current } = draft;
  const [mode, setMode] = useState<"form" | "file">("form");
  const [showAdvanced, setShowAdvanced] = useState(false);
  const [conflict, setConflict] = useState<string | null>(null);
  const [deleting, setDeleting] = useState<{ hash: string; title: string } | null>(null);
  const [leaving, setLeaving] = useState(false);

  const agent = useMemo(() => config.kind === "agent" ? agentFields(current) : null, [config.kind, current]);
  const hasForm = config.kind === "skill" || !!agent;
  const language = config.kind === "hooks" ? "json" : config.kind === "rule" || config.kind === "agent" ? "text" : "markdown";
  const md = useMemo(() => parseMarkdown(current), [current]);
  const dirty = !!file && (draft.dirty || current !== file.content);
  const readOnly = !!file?.readOnly;
  const name = (agent?.name || getString(md, "name")) || path.split("/").slice(-1)[0]?.replace(/\.(?:md|toml)$/, "") || config.noun;
  const isSkill = path.endsWith("/SKILL.md");
  const title = isSkill ? path.split("/").at(-2) || name : name;

  const save = async (replaceHash?: string) => {
    if (!file || readOnly || !dirty || saving || file.path !== path) return;
    try {
      await draft.save(async (text, hash) => {
        const saved = await saveResource(qc, path, hash, text, project);
        toast.success("Saved", { description: config.kind === "memory" ? "New sessions read the new instructions." : "Codex picks it up in new sessions." });
        return saved;
      }, replaceHash);
    } catch (e) {
      if (e instanceof ApiError && e.status === 409) {
        const fresh = await refetch();
        if (fresh.isSuccess && fresh.data.path === path && replaceHash === undefined) setConflict(fresh.data.hash);
        else toast.error("File changed again", "No changes were saved. Review the latest file before retrying.");
      } else toast.error("Couldn't save", errorMessage(e));
    }
  };

  const setField = (key: string, value: unknown) => {
    try {
      setText(serializeMarkdown(setFields(md, { [key]: value })));
    } catch (e) {
      toast.error("Can't use the form", errorMessage(e));
      setMode("file");
    }
  };

  if (isLoading) return <SkeletonRows rows={5} />;
  if (error || !file) return <>
    <ErrorBox error={error ?? new Error("Not found")} retry={() => refetch()} />
    <RecoverFile draftKey={resourceKey({ project, config, path })} />
  </>;

  const fields = config.fields;
  const advanced = config.advanced ?? [];

  return (
    <div>
      {!embedded && (
        <button type="button" onClick={() => (dirty && !saving ? setLeaving(true) : onBack?.())} className="-ml-1 mb-3 inline-flex items-center gap-0.5 rounded-md px-1 py-0.5 text-[13px] text-accent">
          <ChevronLeft className="size-4" aria-hidden /> Back
        </button>
      )}
      {!embedded && (
        <div className="mb-4 flex flex-wrap items-start justify-between gap-3">
          <div className="min-w-0">
            <h2 className="truncate text-[20px] font-semibold tracking-tight">{title}</h2>
            <button
              type="button"
              title="Copy path"
              aria-label="Copy path"
              onClick={copyPath.copy}
              className="mt-0.5 inline-flex max-w-full items-center gap-1 truncate font-mono text-[11.5px] text-fg-faint hover:text-fg"
            >
              <span className="truncate">{path.replace(/^\/Users\/[^/]+/, "~")}</span>
              <Copy className="size-3 shrink-0" aria-hidden />
            </button>
          </div>
          {copyPath.dialog}
          {hasForm && <Segmented
            label="Editor"
            value={mode}
            onChange={setMode}
            options={[
              { value: "form", label: "Form" },
              { value: "file", label: "Edit as file" },
            ]}
          />}
        </div>
      )}
      {readOnly && (
        <Notice icon={<Lock />}>
          This one is managed elsewhere ({file.path.includes("/plugins/") ? "by a plugin" : file.path.includes("/synced/") ? "synced from ChatGPT" : "by your organization"}), so it can only be viewed here.
        </Notice>
      )}
      {config.kind === "skill" && md.error && mode === "form" && (
        <Notice tone="warn">
          The settings block at the top of this file isn&apos;t valid YAML ({md.error}). Fix it in <button type="button" className="underline" onClick={() => setMode("file")}>the file editor</button>.
        </Notice>
      )}
      {mode === "form" && agent ? (
        <div className="glass-pane rounded-well border border-edge p-4">
          {(["name", "description", "model", "model_reasoning_effort", "developer_instructions"] as const).map((key) => {
            const label = { name: "Name", description: "Description", model: "Model", model_reasoning_effort: "Reasoning effort", developer_instructions: "Instructions" }[key];
            const update = (v: string) => setText(setAgentField(current, key, v));
            return (
              <Field key={key} htmlFor={`agent-${key}`} label={label}>
                {key === "developer_instructions" || key === "description" ? (
                  <TextArea id={`agent-${key}`} rows={key === "description" ? 2 : 8} value={agent[key] ?? ""} disabled={readOnly} onChange={(e) => update(e.target.value)} />
                ) : key === "model_reasoning_effort" ? (
                  <AgentEffort project={project} model={agent.model} value={agent[key] ?? ""} disabled={readOnly} onChange={update} />
                ) : (
                  <TextInput id={`agent-${key}`} placeholder={key === "model" ? "Inherit from the conversation" : undefined} value={agent[key] ?? ""} disabled={readOnly} onChange={(e) => update(e.target.value)} />
                )}
              </Field>
            );
          })}
        </div>
      ) : mode === "form" && config.kind === "skill" && !md.error ? (
        <div className="glass-pane rounded-well border border-edge p-4">
          <fieldset disabled={readOnly} className="contents">
            {fields.map((f) => (
              <FieldInput key={f.key} spec={f} md={md} onChange={setField} disabled={readOnly} />
            ))}
            {advanced.length > 0 && (
              <>
                <button type="button" onClick={() => setShowAdvanced((v) => !v)} className="mb-3 text-[12.5px] font-medium text-accent" aria-expanded={showAdvanced}>
                  {showAdvanced ? "Fewer options" : "More options"}
                </button>
                {showAdvanced && advanced.map((f) => <FieldInput key={f.key} spec={f} md={md} onChange={setField} disabled={readOnly} />)}
              </>
            )}
          </fieldset>
          <div className="mb-1.5 mt-1">
            <p className="text-[12.5px] font-medium">{config.bodyLabel}</p>
            {config.bodyHelp && <p className="mt-0.5 text-[12px] text-fg-faint">{config.bodyHelp}</p>}
          </div>
          <CodeEditor language="markdown" ariaLabel={config.bodyLabel} value={md.body} readOnly={readOnly} minHeight={220} onChange={(b) => setText(serializeMarkdown(setBody(md, b)))} onSave={() => dirty && void save()} />
        </div>
      ) : (
        <CodeEditor language={language} ariaLabel={`${title} file`} value={current} readOnly={readOnly} minHeight={360} onChange={setText} onSave={() => dirty && void save()} />
      )}
      {!readOnly && (
        <div className="sticky bottom-0 -mx-1 mt-4 flex flex-wrap items-center gap-2 bg-bg/90 px-1 py-3 backdrop-blur">
          <Button variant="primary" loading={saving} disabled={!dirty} onClick={() => save()}>
            {file.exists ? "Save" : "Create file"}
          </Button>
          <Button variant="ghost" disabled={!dirty || saving} onClick={draft.discard}>
            Discard changes
          </Button>
          <div className="flex-1" />
          {dirty && <span className="text-[12px] text-fg-muted">{draft.changed ? "File changed on disk" : "Unsaved edits"}</span>}
          {file.exists && <HistoryMenu key={file.hash} path={path} onPick={draft.setIfCurrent} />}
          {file.exists && (
            <Button variant="ghost" size="sm" disabled={saving || dirty} className="text-danger" onClick={() => setDeleting({ hash: file.hash, title })}>
              <Trash2 className="size-3.5" aria-hidden /> Delete
            </Button>
          )}
        </div>
      )}
      <ConfirmDialog
        open={conflict !== null}
        onOpenChange={(open) => { if (!open) setConflict(null); }}
        title="This file changed on disk"
        description="Something else (maybe Codex itself) saved this file after you opened it. Keep your version and replace theirs, or load the new version and lose your edits."
        confirmLabel="Replace with mine"
        danger
        onConfirm={() => { if (conflict !== null) return save(conflict); }}
      />
      <ConfirmDialog
        open={leaving}
        onOpenChange={setLeaving}
        title="Discard your changes?"
        description="You have edits that aren't saved yet."
        confirmLabel="Discard"
        danger
        onConfirm={() => { draft.discard(); onBack?.(); }}
      />
      <ConfirmDialog
        open={!!deleting}
        onOpenChange={(open) => { if (!open) setDeleting(null); }}
        title={`Delete ${deleting?.title ?? title}?`}
        description={<>It moves to the Trash on your Mac{isSkill ? " (with the rest of the skill's folder)" : ""}, so you can still get it back from there.</>}
        confirmLabel="Move to Trash"
        danger
        onConfirm={async () => {
          if (!deleting) return;
          try {
            await api.del(`/api/control/resources/item${qs({ path, project: project ?? undefined, baseHash: deleting.hash })}`);
            qc.removeQueries({ queryKey: ["control", "resource", path] });
            await qc.invalidateQueries({ queryKey: ["control", "resources"] });
            toast.success(`${title} moved to the Trash`);
            onBack?.();
          } catch (e) {
            toast.error("Couldn't delete", errorMessage(e));
          }
        }}
      />
      {dirty && conflict === null && <span className="sr-only" aria-live="polite">Unsaved changes</span>}
    </div>
  );
}

export function sourceText(source: ResourceSource): string {
  return GROUP_LABEL[source] ?? sourceLabel(source);
}
