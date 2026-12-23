"use client";

import { useQueryClient } from "@tanstack/react-query";
import { CircleCheck, CircleAlert, ExternalLink, MoreHorizontal, Plug, Plus } from "lucide-react";
import { useState } from "react";
import { Badge, ConfirmDialog, ErrorBox, Field, KeyValueEditor, ListRow, Notice, PageHeader, Section, Segmented, SkeletonRows, SourceChip, StatusText, TagInput, TextInput, Toggle, type KeyValue } from "@/components/control/kit";
import { Button, Dialog, EmptyState, IconButton, Menu, Spinner } from "@/components/ui";
import { api, qs } from "@/lib/api";
import { runAction, useMcp } from "@/lib/control/queries";
import { errorMessage, toast } from "@/lib/toast";
import type { McpServer } from "@/lib/types";
import type { SectionProps } from "@/features/control/shell";

const MASK = "••••••";

function statusOf(s: McpServer): { tone: "ok" | "warn" | "danger" | "neutral" | "accent"; text: string } {
  switch (s.status) {
    case "connected":
      return { tone: "ok", text: s.toolCount ? `Connected · ${s.toolCount} tool${s.toolCount === 1 ? "" : "s"}` : "Connected" };
    case "needs-auth":
      return { tone: "warn", text: "Needs sign-in" };
    case "failed":
      return { tone: "danger", text: "Couldn't connect" };
    case "disabled":
      return { tone: "neutral", text: s.scope === "project" ? "Off in this project" : "Off for all projects" };
    case "pending":
      return { tone: "accent", text: "Connecting…" };
    default:
      return { tone: "neutral", text: s.status };
  }
}

function target(s: McpServer): string {
  const c = s.config ?? {};
  if (typeof c.url === "string") return c.url;
  const args = Array.isArray(c.args) ? (c.args as unknown[]).join(" ") : "";
  return `${typeof c.command === "string" ? c.command : ""} ${args}`.trim();
}

// ---------- add / edit ----------

interface Draft {
  name: string;
  kind: "local" | "remote";
  command: string;
  args: string[];
  env: KeyValue[];
  url: string;
  headers: KeyValue[];
  scope: "user" | "project";
}

function draftFrom(s: McpServer | null, project: string | null): Draft {
  const c = (s?.config ?? {}) as Record<string, unknown>;
  const kv = (o: unknown): KeyValue[] => Object.entries((o as Record<string, string>) ?? {}).map(([key, value]) => ({ key, value, masked: value === MASK }));
  const remote = typeof c.url === "string";
  return {
    name: s?.name ?? "",
    kind: remote ? "remote" : "local",
    command: typeof c.command === "string" ? c.command : "",
    args: Array.isArray(c.args) ? (c.args as unknown[]).map(String) : [],
    env: kv(c.env),
    url: typeof c.url === "string" ? c.url : "",
    headers: kv(c.headers),
    scope: (s?.scope as Draft["scope"]) ?? (project ? "project" : "user"),
  };
}

function toConfig(d: Draft): Record<string, unknown> {
  const map = (rows: KeyValue[]) => Object.fromEntries(rows.filter((r) => r.key.trim()).map((r) => [r.key.trim(), r.masked ? MASK : r.value]));
  if (d.kind === "remote") {
    const headers = map(d.headers);
    return { type: "http", url: d.url.trim(), ...(Object.keys(headers).length ? { headers } : {}) };
  }
  const env = map(d.env);
  return { type: "stdio", command: d.command.trim(), args: d.args, ...(Object.keys(env).length ? { env } : {}) };
}

function ServerDialog({ open, onOpenChange, project, editing }: { open: boolean; onOpenChange(o: boolean): void; project: string | null; editing: McpServer | null }) {
  const qc = useQueryClient();
  const [d, setD] = useState<Draft>(() => draftFrom(editing, project));
  const [testing, setTesting] = useState(false);
  const [tested, setTested] = useState<McpServer | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const set = (patch: Partial<Draft>) => {
    setD((x) => ({ ...x, ...patch }));
    setTested(null);
  };
  const nameOk = /^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$/.test(d.name);
  const ready = nameOk && (d.kind === "local" ? !!d.command.trim() : /^https?:\/\//.test(d.url.trim()));

  const test = async () => {
    setTesting(true);
    setError(null);
    try {
      const r = await api.post<{ server: McpServer }>("/api/control/mcp/test", { project, name: d.name, config: toConfig(d) });
      setTested(r.server);
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setTesting(false);
    }
  };

  const save = async () => {
    setSaving(true);
    setError(null);
    try {
      const body = { project, name: d.name, scope: d.scope, config: toConfig(d) };
      if (editing) await api.put(`/api/control/mcp/${encodeURIComponent(editing.name)}`, body);
      else await api.post("/api/control/mcp", body);
      await qc.invalidateQueries({ queryKey: ["control", "mcp"] });
      toast.success(editing ? `${d.name} updated` : `${d.name} added`, { description: "New sessions can use it right away." });
      onOpenChange(false);
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Dialog open={open} onOpenChange={onOpenChange} title={editing ? `Edit ${editing.name}` : "Add an MCP server"} description="MCP servers give Codex tools and data from other apps." className="max-w-xl">
      <Field label="Name" htmlFor="mcp-name" hint="Letters, numbers, dots and dashes." error={d.name && !nameOk ? "Use letters, numbers, dots and dashes." : null}>
        <TextInput id="mcp-name" value={d.name} disabled={!!editing} autoFocus={!editing} onChange={(e) => set({ name: e.target.value })} placeholder="github" className="font-mono text-[12.5px]" />
      </Field>
      <Field label="How does it run?">
        <Segmented
          label="Server type"
          value={d.kind}
          onChange={(kind) => set({ kind })}
          options={[
            { value: "local", label: "Command on this Mac" },
            { value: "remote", label: "Remote URL" },
          ]}
        />
      </Field>
      {d.kind === "local" ? (
        <>
          <Field label="Command" htmlFor="mcp-cmd" hint="The program that starts the server, e.g. npx, uvx, docker or a full path.">
            <TextInput id="mcp-cmd" value={d.command} onChange={(e) => set({ command: e.target.value })} placeholder="npx" className="font-mono text-[12.5px]" />
          </Field>
          <Field label="Arguments" hint="One per item; press Enter after each.">
            <TagInput label="Arguments" mono values={d.args} onChange={(args) => set({ args })} placeholder="-y @modelcontextprotocol/server-github" />
          </Field>
          <Field label="Environment variables" hint="API keys and other secrets. They stay on this Mac and are hidden here after saving.">
            <KeyValueEditor entries={d.env} onChange={(env) => set({ env })} keyPlaceholder="API_TOKEN" onReveal={editing ? (key) => reveal(project, editing.name, "env", key) : undefined} />
          </Field>
        </>
      ) : (
        <>
          <Field label="URL" htmlFor="mcp-url">
            <TextInput id="mcp-url" value={d.url} onChange={(e) => set({ url: e.target.value })} placeholder="https://mcp.example.com/mcp" className="font-mono text-[12.5px]" />
          </Field>
          <Field label="Headers" hint="Only if the server needs a fixed token. Most servers sign in with OAuth instead.">
            <KeyValueEditor entries={d.headers} onChange={(headers) => set({ headers })} keyPlaceholder="Authorization" valuePlaceholder="Bearer …" addLabel="Add header" onReveal={editing ? (key) => reveal(project, editing.name, "headers", key) : undefined} />
          </Field>
        </>
      )}
      {!editing && (
        <Field label="Available in" hint={d.scope === "project" ? "Saved in .codex/config.toml. Keep private tokens out of shared project files." : undefined}>
          <Segmented
            label="Available in"
            value={d.scope}
            onChange={(scope) => set({ scope })}
            options={[
              { value: "user", label: "All my projects" },
              ...(project
                ? ([
                    { value: "project", label: "This project" },
                  ] as const)
                : []),
            ]}
          />
        </Field>
      )}
      {tested && (
        <div className="mb-3.5 rounded-lg bg-subtle px-3 py-2.5 text-[13px]">
          {tested.status === "connected" ? (
            <p className="flex items-center gap-1.5 font-medium text-ok">
              <CircleCheck className="size-4" aria-hidden /> Connected · {tested.toolCount} tools
            </p>
          ) : tested.status === "needs-auth" ? (
            <p className="flex items-center gap-1.5 font-medium text-warn">
              <CircleAlert className="size-4" aria-hidden /> Reachable — you&apos;ll sign in after saving
            </p>
          ) : (
            <p className="flex items-start gap-1.5 text-danger">
              <CircleAlert className="mt-0.5 size-4 shrink-0" aria-hidden />
              <span>
                <span className="font-medium">Couldn&apos;t connect.</span> {tested.error}
              </span>
            </p>
          )}
          {tested.tools.length > 0 && <p className="mt-1 truncate text-[12px] text-fg-muted">{tested.tools.map((t) => t.name).join(", ")}</p>}
        </div>
      )}
      {error && (
        <p role="alert" className="mb-3 text-[13px] text-danger">
          {error}
        </p>
      )}
      <div className="flex flex-wrap justify-end gap-2">
        <Button variant="ghost" onClick={() => onOpenChange(false)}>
          Cancel
        </Button>
        <Button onClick={test} loading={testing} disabled={!ready}>
          Test connection
        </Button>
        <Button variant="primary" onClick={save} loading={saving} disabled={!ready}>
          {editing ? "Save" : "Add server"}
        </Button>
      </div>
    </Dialog>
  );
}

async function reveal(project: string | null, name: string, field: "env" | "headers", key: string): Promise<string | null> {
  try {
    const r = await api.get<{ value: string | null }>(`/api/control/mcp/${encodeURIComponent(name)}/secret${qs({ project: project ?? undefined, field, key })}`);
    return r.value;
  } catch (e) {
    toast.error("Couldn't show the value", errorMessage(e));
    return null;
  }
}

// ---------- sign-in ----------

function SignInDialog({ server, project, onClose }: { server: McpServer; project: string | null; onClose(): void }) {
  const qc = useQueryClient();
  const [url, setUrl] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const start = async () => {
    setBusy(true);
    setError(null);
    try {
      const r = await api.post<{ authUrl?: string }>(`/api/control/mcp/${encodeURIComponent(server.name)}/login`, { project });
      if (!r.authUrl) throw new Error("The server didn't return a sign-in link.");
      const auth = new URL(r.authUrl);
      if (auth.protocol !== "https:" && !(auth.protocol === "http:" && ["127.0.0.1", "localhost", "[::1]"].includes(auth.hostname))) throw new Error("This sign-in link is not secure.");
      setUrl(auth.href);
      window.open(auth.href, "_blank", "noopener,noreferrer");
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open onOpenChange={(o) => !o && onClose()} title={`Sign in to ${server.name}`} description="Opens the service's sign-in page in a new tab.">
      {!url ? (
        <Button variant="primary" onClick={start} loading={busy}>
          <ExternalLink className="size-3.5" aria-hidden /> Open sign-in page
        </Button>
      ) : (
        <>
          <p className="mb-3 text-[13px] leading-relaxed text-fg-muted">
            Finish signing in on this Mac, then select Done to refresh the connection.{" "}
            <a href={url} target="_blank" rel="noopener noreferrer" className="text-accent underline">
              Open it again
            </a>
          </p>
          <div className="flex justify-end gap-2">
            <Button
              variant="ghost"
              onClick={() => {
                void qc.invalidateQueries({ queryKey: ["control", "mcp"] });
                onClose();
              }}
            >
              Done
            </Button>
          </div>
        </>
      )}
      {error && (
        <p role="alert" className="mt-3 text-[13px] text-danger">
          {error}
        </p>
      )}
    </Dialog>
  );
}

// ---------- details ----------

function DetailsDialog({ server, onClose }: { server: McpServer; onClose(): void }) {
  const st = statusOf(server);
  return (
    <Dialog open onOpenChange={(o) => !o && onClose()} title={server.name} description={<StatusText tone={st.tone}>{st.text}</StatusText>} className="max-w-xl">
      {server.error && <Notice tone="warn">{server.error}</Notice>}
      <dl className="mb-4 grid grid-cols-[110px_1fr] gap-x-3 gap-y-1.5 text-[13px]">
        <dt className="text-fg-muted">Runs</dt>
        <dd className="min-w-0 break-all font-mono text-[12px]">{target(server) || "—"}</dd>
        <dt className="text-fg-muted">Type</dt>
        <dd>{server.transport ?? "—"}</dd>
        <dt className="text-fg-muted">Comes from</dt>
        <dd>
          <SourceChip source={server.source ?? server.scope} prefix="" />
        </dd>
      </dl>
      <p className="mb-1.5 text-[12.5px] font-medium">Tools</p>
      {server.tools.length === 0 ? (
        <p className="text-[13px] text-fg-muted">{server.status === "connected" ? "This server has no tools." : "Tools appear once it's connected."}</p>
      ) : (
        <ul className="divide-y divide-line rounded-lg border border-line">
          {server.tools.map((t) => (
            <li key={t.name} className="px-3 py-2">
              <div className="flex flex-wrap items-center gap-1.5">
                <span className="font-mono text-[12.5px]">{t.name}</span>
                {t.readOnly && <Badge tone="ok">read-only</Badge>}
                {t.destructive && <Badge tone="danger">can change things</Badge>}
              </div>
              {t.description && <p className="mt-0.5 line-clamp-2 text-[12px] text-fg-muted">{t.description}</p>}
            </li>
          ))}
        </ul>
      )}
    </Dialog>
  );
}

// ---------- page ----------

export default function Mcp({ project }: SectionProps) {
  const qc = useQueryClient();
  const { data, isLoading, error, refetch, isFetching } = useMcp(project);
  const [editing, setEditing] = useState<McpServer | null | "new">(null);
  const [details, setDetails] = useState<McpServer | null>(null);
  const [signIn, setSignIn] = useState<McpServer | null>(null);
  const [removing, setRemoving] = useState<McpServer | null>(null);
  const servers = data?.servers ?? [];

  const action = async (s: McpServer, act: string, body: Record<string, unknown> = {}, done?: string) => {
    await runAction(`Couldn't ${act.replace("-", " ")} ${s.name}`, () => api.post(`/api/control/mcp/${encodeURIComponent(s.name)}/${act}`, { project, ...body }), done);
    await qc.invalidateQueries({ queryKey: ["control", "mcp"] });
  };

  return (
    <>
      <PageHeader
        title="MCP servers"
        description="Connect Codex to other apps and data — GitHub, databases, design tools — through the Model Context Protocol."
        actions={
          <Button variant="primary" size="sm" onClick={() => setEditing("new")}>
            <Plus className="size-3.5" aria-hidden /> Add server
          </Button>
        }
      />
      {error ? (
        <ErrorBox error={error} retry={() => refetch()} />
      ) : isLoading ? (
        <Section flush>
          <div className="flex items-center gap-2 border-b border-line px-4 py-2.5 text-[12.5px] text-fg-muted">
            <Spinner className="size-3.5" /> Connecting to your servers…
          </div>
          <SkeletonRows rows={3} />
        </Section>
      ) : servers.length === 0 ? (
        <Section flush>
          <EmptyState icon={<Plug />} title="No MCP servers yet">
            Add one to give Codex new tools. Most services publish an MCP server you can add with a command or a URL.
          </EmptyState>
        </Section>
      ) : (
        <Section flush actions={isFetching ? <Spinner className="size-3.5" /> : null}>
          {servers.map((s) => {
            const st = statusOf(s);
            return (
              <ListRow
                key={`${s.source}:${s.name}`}
                title={s.name}
                description={
                  <>
                    <StatusText tone={st.tone}>{st.text}</StatusText>
                    {s.status === "failed" && s.error && <span className="mt-0.5 block truncate text-fg-faint">{s.error}</span>}
                  </>
                }
                meta={s.source && s.source !== "user" ? <SourceChip source={s.source} prefix="" /> : null}
                onClick={() => setDetails(s)}
                actions={
                  <>
                    {s.status === "needs-auth" && (
                      <Button size="sm" onClick={() => setSignIn(s)}>
                        Sign in
                      </Button>
                    )}
                    {s.editable && s.scope !== "dynamic" && (
                      <Toggle label={`Use ${s.name} ${s.scope === "project" ? "in this project" : "in all projects"}`} checked={s.status !== "disabled"} onChange={(on) => action(s, "toggle", { enabled: on }, `${s.name} turned ${on ? "on" : "off"}`)} />
                    )}
                    <Menu.Root>
                      <Menu.Trigger asChild>
                        <IconButton label={`More for ${s.name}`} size="sm">
                          <MoreHorizontal className="size-4" />
                        </IconButton>
                      </Menu.Trigger>
                      <Menu.Content>
                        <Menu.Item onSelect={() => setDetails(s)}>Details and tools</Menu.Item>
                        <Menu.Item onSelect={() => action(s, "reconnect", {}, `Reconnecting ${s.name}`)}>Reconnect</Menu.Item>
                        {s.status === "needs-auth" ? (
                          <Menu.Item onSelect={() => setSignIn(s)}>Sign in…</Menu.Item>
                        ) : (
                          s.transport !== "stdio" && <Menu.Item onSelect={() => action(s, "logout", {}, `Signed out of ${s.name}`)}>Sign out</Menu.Item>
                        )}
                        {s.editable && (
                          <>
                            <Menu.Separator />
                            <Menu.Item onSelect={() => setEditing(s)}>Edit…</Menu.Item>
                            <Menu.Item danger onSelect={() => setRemoving(s)}>
                              Remove…
                            </Menu.Item>
                          </>
                        )}
                      </Menu.Content>
                    </Menu.Root>
                  </>
                }
              />
            );
          })}
        </Section>
      )}
      {editing && <ServerDialog key={editing === "new" ? "new" : editing.name} open onOpenChange={(o) => !o && setEditing(null)} project={project} editing={editing === "new" ? null : editing} />}
      {details && <DetailsDialog server={details} onClose={() => setDetails(null)} />}
      {signIn && <SignInDialog server={signIn} project={project} onClose={() => setSignIn(null)} />}
      <ConfirmDialog
        open={!!removing}
        onOpenChange={(o) => !o && setRemoving(null)}
        title={`Remove ${removing?.name ?? ""}?`}
        description="Codex won't be able to use its tools anymore. You can add it again later."
        confirmLabel="Remove"
        danger
        onConfirm={async () => {
          if (!removing) return;
          await runAction("Couldn't remove", () => api.del(`/api/control/mcp/${encodeURIComponent(removing.name)}${qs({ project: project ?? undefined, scope: removing.scope ?? "user" })}`), `${removing.name} removed`);
          await qc.invalidateQueries({ queryKey: ["control", "mcp"] });
        }}
      />
    </>
  );
}
