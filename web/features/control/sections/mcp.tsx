"use client";

import { useQueryClient } from "@tanstack/react-query";
import { CircleCheck, CircleAlert, ExternalLink, MoreHorizontal, Plug, Plus, X } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { Badge, ConfirmDialog, ErrorBox, Field, KeyValueEditor, ListRow, Notice, PageHeader, Section, Segmented, SkeletonRows, SourceChip, StatusText, TextArea, TextInput, Toggle, type KeyValue } from "@/components/control/kit";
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
  argument: string;
  env: KeyValue[];
  url: string;
  headers: KeyValue[];
  scope: "user" | "project";
}

function draftFrom(s: McpServer | null, project: string | null): Draft {
  const c = (s?.config ?? {}) as Record<string, unknown>;
  const kv = (o: unknown): KeyValue[] => Object.entries((o as Record<string, string>) ?? {}).map(([key, value]) => ({ key, value, masked: value === MASK, originalKey: key }));
  const remote = typeof c.url === "string";
  return {
    name: s?.name ?? "",
    kind: remote ? "remote" : "local",
    command: typeof c.command === "string" ? c.command : "",
    argument: "",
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
  return { type: "stdio", command: d.command.trim(), args: d.argument ? [...d.args, d.argument] : d.args, ...(Object.keys(env).length ? { env } : {}) };
}

function ArgumentEditor({ draft, change }: { draft: Draft; change(patch: Partial<Draft>): void }) {
  const append = () => change({ args: [...draft.args, draft.argument], argument: "" });
  return (
    <div className="space-y-1.5">
      {draft.args.map((value, index) => (
        <div key={index} className="flex items-center gap-2 text-[12px]">
          <span className="tabular-nums text-fg-muted">{index + 1}</span>
          <code className="min-w-0 flex-1 whitespace-pre-wrap break-all rounded bg-subtle px-2 py-1">{JSON.stringify(value)}</code>
          <IconButton size="sm" label={`Remove argument ${index + 1}`} onClick={() => change({ args: draft.args.filter((_, i) => i !== index) })}>
            <X className="size-3.5" />
          </IconButton>
        </div>
      ))}
      <div className="flex items-center gap-1.5">
        <TextArea rows={2} aria-label="Arguments" value={draft.argument} placeholder="One argument at a time"
          className="min-w-0 flex-1 font-mono text-[12.5px]" onChange={(e) => change({ argument: e.target.value })}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) { e.preventDefault(); append(); }
          }} />
        <Button size="sm" variant="ghost" onClick={append}>{draft.argument ? "Add argument" : "Add empty argument"}</Button>
      </div>
    </div>
  );
}

function entryError(draft: Draft): string | null {
  const local = draft.kind === "local";
  const entries = local ? draft.env : draft.headers;
  const keys = entries.map((r) => local ? r.key : r.key.toLowerCase());
  if (entries.some((r) => !r.key.trim() || r.key.trim() !== r.key)) return "Enter a name without leading or trailing spaces for each row.";
  if (new Set(keys).size !== keys.length) return "Each row needs a unique name.";
  if (entries.some((r) => r.masked && r.originalKey !== r.key)) return "Re-enter the value after renaming a masked key.";
  if (entries.some((r) => !r.masked && r.value === MASK)) return "Enter a replacement value instead of the masking characters.";
  return null;
}

function ServerDialog({ open, onOpenChange, project, editing }: { open: boolean; onOpenChange(o: boolean): void; project: string | null; editing: McpServer | null }) {
  const qc = useQueryClient();
  const [d, setD] = useState<Draft>(() => draftFrom(editing, project));
  const [testing, setTesting] = useState(false);
  const [probe, setProbe] = useState<{ draft: Draft; server?: McpServer; error?: string } | null>(null);
  const tested = probe?.draft === d ? probe.server : null;
  const invalid = entryError(d);
  const probeError = probe?.draft === d ? probe.error : null;
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const set = (patch: Partial<Draft>) => {
    setD((x) => ({ ...x, ...patch }));
    setProbe(null);
    setError(null);
  };
  const nameOk = /^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$/.test(d.name);
  const ready = !invalid && (!editing || !!editing.revision) && nameOk && (d.kind === "local" ? !!d.command.trim() : /^https?:\/\//.test(d.url.trim()));

  const test = async () => {
    if (!ready || testing || saving) return;
    setProbe(null);
    setTesting(true);
    setError(null);
    try {
      const r = await api.post<{ server: McpServer }>("/api/control/mcp/test", { project, name: d.name, config: toConfig(d), scope: d.scope, revision: editing?.revision });
      setProbe({ draft: d, server: r.server });
    } catch (e) {
      setProbe({ draft: d, error: errorMessage(e) });
    } finally {
      setTesting(false);
    }
  };

  const save = async () => {
    if (!ready || testing || saving) return;
    setSaving(true);
    setError(null);
    try {
      const body = { project, name: d.name, scope: d.scope, config: toConfig(d), revision: editing?.revision };
      if (editing) await api.put(`/api/control/mcp/${encodeURIComponent(editing.name)}`, body);
      else await api.post("/api/control/mcp", body);
      await qc.invalidateQueries({ queryKey: ["control", "mcp"] });
      toast.success(editing ? `${d.name} updated` : `${d.name} added`, { description: "New sessions can use it right away." });
      onOpenChange(false);
    } catch (e) {
      setError(errorMessage(e));
      void qc.invalidateQueries({ queryKey: ["control", "mcp"] });
    } finally {
      setSaving(false);
    }
  };

  return (
    <Dialog open={open} onOpenChange={(open) => { if (!saving) onOpenChange(open); }} title={editing ? `Edit ${editing.name}` : "Add an MCP server"} description="MCP servers give Codex tools and data from other apps." className="max-w-xl">
      <fieldset disabled={saving} className="min-w-0">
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
          <Field label="Arguments" hint="Enter adds an argument. Shift+Enter adds a line break. Spaces, commas and repeated flags are kept.">
            <ArgumentEditor draft={d} change={set} />
          </Field>
          <Field label="Environment variables" hint="API keys and other secrets. They stay on this Mac and are hidden here after saving.">
            <KeyValueEditor entries={d.env} onChange={(env) => set({ env })} keyPlaceholder="API_TOKEN" onReveal={editing ? (key) => reveal(project, editing, "env", key) : undefined} />
          </Field>
        </>
      ) : (
        <>
          <Field label="URL" htmlFor="mcp-url">
            <TextInput id="mcp-url" value={d.url} onChange={(e) => set({ url: e.target.value })} placeholder="https://mcp.example.com/mcp" className="font-mono text-[12.5px]" />
          </Field>
          <Field label="Headers" hint="Only if the server needs a fixed token. Most servers sign in with OAuth instead.">
            <KeyValueEditor entries={d.headers} onChange={(headers) => set({ headers })} keyPlaceholder="Authorization" valuePlaceholder="Bearer …" addLabel="Add header" onReveal={editing ? (key) => reveal(project, editing, "headers", key) : undefined} />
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
      </fieldset>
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
      {(error || invalid || probeError) && (
        <p role="alert" className="mb-3 text-[13px] text-danger">
          {error || invalid || probeError}
        </p>
      )}
      <div className="flex flex-wrap justify-end gap-2">
        <Button variant="ghost" disabled={saving} onClick={() => onOpenChange(false)}>
          Cancel
        </Button>
        <Button onClick={test} loading={testing} disabled={!ready || saving}>
          Test connection
        </Button>
        <Button variant="primary" onClick={save} loading={saving} disabled={!ready || testing}>
          {editing ? "Save" : "Add server"}
        </Button>
      </div>
    </Dialog>
  );
}

async function reveal(project: string | null, server: McpServer, field: "env" | "headers", key: string): Promise<string | null> {
  try {
    const r = await api.get<{ value: string | null }>(`/api/control/mcp/${encodeURIComponent(server.name)}/secret${qs({ project: project ?? undefined, field, key, scope: server.scope ?? undefined, revision: server.revision ?? undefined })}`);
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

  const endpoint = `/api/control/mcp/${encodeURIComponent(server.name)}`;
  const generation = useRef(0);
  const handle = useRef<string | null>(null);
  const release = useCallback((loginHandle: string | null) => {
    if (!loginHandle) return;
    if (handle.current === loginHandle) handle.current = null;
    void api.postKeepalive(endpoint + "/close-login", { loginHandle }).catch(() => {
      toast.error("Couldn’t close the sign-in", "The request will expire automatically.");
    });
  }, [endpoint]);

  useEffect(() => {
    const close = () => {
      generation.current++;
      release(handle.current);
    };
    const restore = (event: PageTransitionEvent) => {
      if (!event.persisted) return;
      setUrl(null);
      setBusy(false);
    };
    window.addEventListener("pagehide", close);
    window.addEventListener("pageshow", restore);
    return () => {
      window.removeEventListener("pagehide", close);
      window.removeEventListener("pageshow", restore);
      close();
    };
  }, [release]);

  const start = async () => {
    if (busy) return;
    const request = ++generation.current;
    setBusy(true);
    setError(null);
    try {
      const r = await api.post<{ authUrl?: string; loginHandle: string }>(endpoint + "/login", { project, requireReceipt: true }, AbortSignal.timeout(35_000));
      if (request !== generation.current) return release(r.loginHandle);
      handle.current = r.loginHandle;
      if (!r.authUrl) throw new Error("The server didn't return a sign-in link.");
      const auth = new URL(r.authUrl);
      if (auth.protocol !== "https:" && !(auth.protocol === "http:" && ["127.0.0.1", "localhost", "[::1]"].includes(auth.hostname))) throw new Error("This sign-in link is not secure.");
      const { active } = await api.post<{ active: boolean }>(endpoint + "/confirm-login",
        { loginHandle: r.loginHandle }, AbortSignal.timeout(10_000));
      if (request !== generation.current) return;
      if (!active) {
        void qc.invalidateQueries({ queryKey: ["control", "mcp"] });
        throw new Error("This sign-in request ended. Check the server status or try again.");
      }
      setUrl(auth.href);
      window.open(auth.href, "_blank", "noopener,noreferrer");
    } catch (e) {
      if (request === generation.current) {
        release(handle.current);
        setError(errorMessage(e));
      }
    } finally {
      if (request === generation.current) setBusy(false);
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
            Finish signing in on this Mac, then select Done. Closing the dialog ends this sign-in request.{" "}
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

export default function Mcp(props: SectionProps) {
  return <ScopedMcp key={props.project ?? ""} {...props} />;
}

function ScopedMcp({ project }: SectionProps) {
  const qc = useQueryClient();
  const { data, isLoading, error, refetch, isFetching } = useMcp(project);
  const [editing, setEditing] = useState<McpServer | null | "new">(null);
  const [details, setDetails] = useState<McpServer | null>(null);
  const [signIn, setSignIn] = useState<McpServer | null>(null);
  const [removing, setRemoving] = useState<McpServer | null>(null);
  const servers = data?.servers ?? [];

  const action = async (s: McpServer, act: string, body: Record<string, unknown> = {}, done?: string) => {
    const result = await runAction(`Couldn't ${act.replace("-", " ")} ${s.name}`, () =>
      api.post<{ reloaded: number; failed: string[] } | null>(`/api/control/mcp/${encodeURIComponent(s.name)}/${act}`, { project, scope: s.scope, revision: s.revision, ...body }), done);
    if (act === "reconnect" && result) {
      if (result.failed.length > 0) toast.error("Some sessions couldn’t reconnect", `${result.reloaded} reloaded. ${result.failed.length} failed. Try again when those sessions are idle.`);
      else if (result.reloaded) toast.success(`MCP settings reloaded in ${result.reloaded} idle session${result.reloaded === 1 ? "" : "s"}`);
      else toast.info("Server reachable. No idle Codex sessions needed a reload.");
    }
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
                        <Menu.Item onSelect={() => action(s, "reconnect")}>Reconnect</Menu.Item>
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
          await runAction("Couldn't remove", () => api.del(`/api/control/mcp/${encodeURIComponent(removing.name)}${qs({ project: project ?? undefined, scope: removing.scope ?? "user", revision: removing.revision ?? undefined })}`), `${removing.name} removed`);
          await qc.invalidateQueries({ queryKey: ["control", "mcp"] });
        }}
      />
    </>
  );
}
