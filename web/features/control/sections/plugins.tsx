"use client";

import { useQueryClient } from "@tanstack/react-query";
import { MoreHorizontal, Puzzle, RefreshCw, Search, Store, TriangleAlert } from "lucide-react";
import { useDeferredValue, useEffect, useMemo, useState } from "react";
import { Badge, ConfirmDialog, ErrorBox, Field, ListRow, Notice, PageHeader, Section, Segmented, SkeletonRows, TextInput, Toggle } from "@/components/control/kit";
import { Button, Dialog, EmptyState, IconButton, Menu } from "@/components/ui";
import { api, uncertainWrite } from "@/lib/api";
import { runAction, useJobs, useMarketplaces, usePlugins, type CatalogPlugin, type Plugin } from "@/lib/control/queries";
import { errorMessage } from "@/lib/toast";
import type { JobInfo } from "@/lib/types";
import { JobProgress, useJobRunner } from "@/features/control/jobs";
import { useControlNav } from "@/features/control/nav";

const PAGE = 40;

const shortName = (id: string) => id.split("@")[0] ?? id;
const formatCount = (n: number) => (n >= 1_000_000 ? `${(n / 1_000_000).toFixed(1)}M` : n >= 1000 ? `${Math.round(n / 1000)}k` : String(n));

function Installed() {
  const qc = useQueryClient();
  const { data, isLoading, error, refetch } = usePlugins(false);
  const catalog = qc.getQueryData<{ available: CatalogPlugin[] }>(["control", "plugins", true]);
  const runner = useJobRunner();
  const [removing, setRemoving] = useState<Plugin | null>(null);
  const [details, setDetails] = useState<{ id: string; text: string | null } | null>(null);
  const plugins = data?.installed ?? [];

  const act = (p: Plugin, action: string, body: Record<string, unknown> = {}) =>
    runner.run(`Couldn't ${action} ${shortName(p.id)}`, () => api.post<{ job: JobInfo }>(`/api/control/plugins/${encodeURIComponent(p.id)}/${action}`, { scope: p.scope, ...body }));

  return (
    <>
      {runner.job && (
        <div className="mb-4">
          <JobProgress job={runner.job} compact />
        </div>
      )}
      {error ? (
        <ErrorBox error={error} retry={() => refetch()} />
      ) : isLoading ? (
        <Section flush>
          <SkeletonRows rows={4} />
        </Section>
      ) : plugins.length === 0 ? (
        <Section flush>
          <EmptyState icon={<Puzzle />} title="No plugins installed">
            Plugins bundle commands, agents, skills, hooks and MCP servers. Browse the catalog to add one.
          </EmptyState>
        </Section>
      ) : (
        <Section flush>
          {plugins.map((p) => {
            const info = catalog?.available.find((c) => c.pluginId === p.id);
            const notes = typeof p.notes === "string" ? p.notes : null;
            return (
              <ListRow
                key={`${p.id}:${p.scope}`}
                title={shortName(p.id)}
                description={
                  <>
                    {info?.description ?? <span className="text-fg-faint">{p.id}</span>}
                    {notes && (
                      <span className="mt-1 flex items-start gap-1 text-warn">
                        <TriangleAlert className="mt-0.5 size-3 shrink-0" aria-hidden /> {notes}
                      </span>
                    )}
                  </>
                }
                meta={
                  <>
                    {p.version && <Badge>v{p.version}</Badge>}
                    {p.scope && p.scope !== "user" && <Badge>{p.scope === "project" ? "project" : "this project · me"}</Badge>}
                  </>
                }
                actions={
                  <>
                    <Toggle
                      label={`${shortName(p.id)} enabled`}
                      checked={!!p.enabled}
                      onChange={(on) =>
                        runAction(`Couldn't ${on ? "enable" : "disable"} ${shortName(p.id)}`, () => api.post(`/api/control/plugins/${encodeURIComponent(p.id)}/${on ? "enable" : "disable"}`, { scope: p.scope }), `${shortName(p.id)} ${on ? "enabled" : "disabled"}`).then(() =>
                          qc.invalidateQueries({ queryKey: ["control", "plugins"] }),
                        )
                      }
                    />
                    <Menu.Root>
                      <Menu.Trigger asChild>
                        <IconButton label={`More for ${shortName(p.id)}`} size="sm">
                          <MoreHorizontal className="size-4" />
                        </IconButton>
                      </Menu.Trigger>
                      <Menu.Content>
                        <Menu.Item
                          onSelect={async () => {
                            setDetails({ id: p.id, text: null });
                            const r = await api.get<{ text: string }>(`/api/control/plugins/${encodeURIComponent(p.id)}/details`).catch((e) => ({ text: errorMessage(e) }));
                            setDetails({ id: p.id, text: r.text });
                          }}
                        >
                          What&apos;s inside
                        </Menu.Item>
                        <Menu.Item onSelect={() => void act(p, "update")}>Update</Menu.Item>
                        <Menu.Separator />
                        <Menu.Item danger onSelect={() => setRemoving(p)}>
                          Uninstall…
                        </Menu.Item>
                      </Menu.Content>
                    </Menu.Root>
                  </>
                }
              />
            );
          })}
        </Section>
      )}
      {details && (
        <Dialog open onOpenChange={(o) => !o && setDetails(null)} title={shortName(details.id)} description={details.id}>
          {details.text === null ? <SkeletonRows rows={3} /> : <pre className="whitespace-pre-wrap break-words font-mono text-[12px] leading-relaxed text-fg-muted">{details.text}</pre>}
        </Dialog>
      )}
      <ConfirmDialog
        open={!!removing}
        onOpenChange={(o) => !o && setRemoving(null)}
        title={`Uninstall ${removing ? shortName(removing.id) : ""}?`}
        description="The plugin’s skills, agents, hooks and MCP servers will no longer be available."
        confirmLabel="Uninstall"
        danger
        onConfirm={async () => {
          if (removing) await act(removing, "uninstall");
        }}
      />
    </>
  );
}

function Browse() {
  const { data, isLoading, error, refetch } = usePlugins(true);
  const [query, setQuery] = useState("");
  const deferred = useDeferredValue(query);
  const [limit, setLimit] = useState(PAGE);
  const { data: jobData } = useJobs();
  const running = new Map(jobData?.jobs.filter((j) => j.pluginId && j.status === "running").map((job) => [job.pluginId, job.id]));
  const [installing, setInstalling] = useState<{ plugin: CatalogPlugin; existingId?: string } | null>(null);
  const installed = useMemo(() => new Set((data?.installed ?? []).map((p) => p.id)), [data]);
  const results = useMemo(() => {
    const q = deferred.trim().toLowerCase();
    const list = (data?.available ?? []).filter((p) => !q || p.name.toLowerCase().includes(q) || (p.description ?? "").toLowerCase().includes(q));
    return list.sort((a, b) => (b.installCount ?? 0) - (a.installCount ?? 0) || a.name.localeCompare(b.name));
  }, [data, deferred]);

  return (
    <>
      <div className="relative mb-4">
        <Search className="pointer-events-none absolute left-3 top-1/2 size-4 -translate-y-1/2 text-fg-faint" aria-hidden />
        <TextInput
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            setLimit(PAGE);
          }}
          placeholder={data ? `Search ${data.available.length.toLocaleString()} plugins` : "Search plugins"}
          aria-label="Search plugins"
          className="pl-9"
        />
      </div>
      {error ? (
        <ErrorBox error={error} retry={() => refetch()} />
      ) : isLoading ? (
        <Section flush>
          <SkeletonRows rows={6} />
        </Section>
      ) : results.length === 0 ? (
        <Section flush>
          <EmptyState icon={<Search />} title="No plugins match">
            Try another word, or add a marketplace that has it.
          </EmptyState>
        </Section>
      ) : (
        <Section flush>
          {results.slice(0, limit).map((p) => (
            <ListRow
              key={p.pluginId}
              title={p.name}
              description={p.description}
              meta={
                <>
                  {p.marketplaceName && <Badge>{p.marketplaceName}</Badge>}
                  {p.installCount ? <Badge>{formatCount(p.installCount)} installs</Badge> : null}
                </>
              }
              actions={
                installed.has(p.pluginId) ? (
                  <Badge tone="ok">Installed</Badge>
                ) : (
                  <Button size="sm" onClick={() => setInstalling({ plugin: p, existingId: running.get(p.pluginId) })}>
                    {running.has(p.pluginId) ? "Show progress" : "Install"}
                  </Button>
                )
              }
            />
          ))}
          {results.length > limit && (
            <div className="border-t border-line p-2 text-center">
              <Button variant="ghost" size="sm" onClick={() => setLimit((l) => l + PAGE)}>
                Show more ({(results.length - limit).toLocaleString()} left)
              </Button>
            </div>
          )}
        </Section>
      )}
      {installing && <InstallDialog {...installing} onClose={() => setInstalling(null)} />}
    </>
  );
}

function InstallDialog({ plugin, existingId, onClose }: { plugin: CatalogPlugin; existingId?: string; onClose(): void }) {
  const runner = useJobRunner();
  const { data, refetch } = useJobs();
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [requestId, setRequestId] = useState<string | null>(null);
  // A retry in another tab must never take over an open dialog's Cancel.
  // Preserve the result if the bounded job journal later evicts this entry.
  const [completed, setCompleted] = useState<JobInfo | null>(null);
  const job = completed ?? runner.job ?? data?.jobs.find((j) => existingId
    ? j.id === existingId
    : requestId && j.pluginId === plugin.pluginId && j.requestId === requestId);
  const pending = !job && !!requestId;

  useEffect(() => {
    // An accepted install can become visible before the HTTP response, or
    // even when that response is lost. Only observe it, never repeat the POST.
    if (!pending) return;
    const timer = setInterval(() => { void refetch({ cancelRefetch: false }); }, 2_000);
    return () => clearInterval(timer);
  }, [pending, refetch]);

  const install = async () => {
    if (busy || job || requestId || existingId) return;
    setBusy(true);
    setError(null);
    try {
      const id = crypto.randomUUID();
      setRequestId(id);
      await runner.start(() => api.post<{ job: JobInfo }>("/api/control/plugins/install",
        { id: plugin.pluginId, scope: "user", requestId: id }, AbortSignal.timeout(15_000)));
    } catch (e) {
      if (uncertainWrite(e)) {
        setError("The reply was lost. Checking for the installation. Check Installed before trying again.");
        void refetch({ cancelRefetch: false });
      } else {
        setRequestId(null);
        setError(errorMessage(e));
      }
    } finally {
      setBusy(false);
    }
  };
  const running = job?.status === "running";
  const active = pending || running;
  const dismiss = running ? "Run in background" : pending || (existingId && !job) ? "Close" : job ? "Done" : "Cancel";
  return (
    <Dialog open hideClose={active} onOpenChange={(o) => !o && !active && onClose()} title={`Install ${plugin.name}`} description={plugin.description}>
      <Notice>
        Plugins can add commands, agents, hooks and MCP servers that run on your Mac. Install only plugins you trust. It&apos;s installed for all your projects; new sessions pick it up.
      </Notice>
      {job && (
        <div className="mb-3">
          <JobProgress job={job} onDone={setCompleted} />
        </div>
      )}
      {existingId && !job && <p role="alert" className="mb-3 text-[13px] text-danger">Progress is no longer available. Check Installed before trying again.</p>}
      {!job && error && (
        <p role="alert" className="mb-3 text-[13px] text-danger">{error}</p>
      )}
      <div className="flex justify-end gap-2">
        {!(pending && busy) && <Button variant="ghost" onClick={onClose}>{dismiss}</Button>}
        {!existingId && !job && (!pending || busy) && (
          <Button variant="primary" onClick={install} loading={busy}>Install</Button>
        )}
      </div>
    </Dialog>
  );
}

interface Marketplace {
  name: string;
  source?: string;
  repo?: string;
  url?: string;
  path?: string;
}

function Marketplaces() {
  const qc = useQueryClient();
  const { data, isLoading, error, refetch } = useMarketplaces();
  const runner = useJobRunner();
  const [adding, setAdding] = useState(false);
  const [source, setSource] = useState("");
  const [removing, setRemoving] = useState<Marketplace | null>(null);
  const list = (Array.isArray(data?.marketplaces) ? data.marketplaces : []) as Marketplace[];
  return (
    <>
      <div className="mb-4 flex flex-wrap gap-2">
        <Button variant="primary" size="sm" onClick={() => setAdding(true)}>
          Add marketplace
        </Button>
        <Button size="sm" onClick={() => runner.run("Couldn't update marketplaces", () => api.post<{ job: JobInfo }>("/api/control/marketplaces/all/update"))}>
          <RefreshCw className="size-3.5" aria-hidden /> Update all
        </Button>
      </div>
      {runner.job && (
        <div className="mb-4">
          <JobProgress job={runner.job} compact onDone={() => qc.invalidateQueries({ queryKey: ["control", "plugins"] })} />
        </div>
      )}
      {error ? (
        <ErrorBox error={error} retry={() => refetch()} />
      ) : isLoading ? (
        <Section flush>
          <SkeletonRows rows={2} />
        </Section>
      ) : list.length === 0 ? (
        <Section flush>
          <EmptyState icon={<Store />} title="No marketplaces">
            A marketplace is a catalog of plugins, usually a GitHub repository.
          </EmptyState>
        </Section>
      ) : (
        <Section flush>
          {list.map((m) => (
            <ListRow
              key={m.name}
              leading={<Store className="size-4 text-fg-faint" aria-hidden />}
              title={m.name}
              description={<span className="font-mono text-[11.5px]">{m.repo ?? m.url ?? m.path ?? m.source}</span>}
              actions={
                <Menu.Root>
                  <Menu.Trigger asChild>
                    <IconButton label={`More for ${m.name}`} size="sm">
                      <MoreHorizontal className="size-4" />
                    </IconButton>
                  </Menu.Trigger>
                  <Menu.Content>
                    <Menu.Item onSelect={() => void runner.run(`Couldn't update ${m.name}`, () => api.post<{ job: JobInfo }>(`/api/control/marketplaces/${encodeURIComponent(m.name)}/update`))}>Update</Menu.Item>
                    <Menu.Item danger onSelect={() => setRemoving(m)}>
                      Remove…
                    </Menu.Item>
                  </Menu.Content>
                </Menu.Root>
              }
            />
          ))}
        </Section>
      )}
      <Dialog open={adding} onOpenChange={setAdding} title="Add a marketplace" description="Plugins from it appear under Browse.">
        <form
          onSubmit={async (e) => {
            e.preventDefault();
            if (await runner.run("Couldn't add the marketplace", () => api.post<{ job: JobInfo }>("/api/control/marketplaces", { source: source.trim() }))) {
              setAdding(false);
              setSource("");
            }
          }}
        >
          <Field label="Where is it?" htmlFor="mk-src" hint="A GitHub repository (owner/repo), a git URL, or a folder on this Mac.">
            <TextInput id="mk-src" autoFocus value={source} onChange={(e) => setSource(e.target.value)} placeholder="owner/plugin-catalog" className="font-mono text-[12.5px]" />
          </Field>
          <div className="flex justify-end gap-2">
            <Button type="button" variant="ghost" onClick={() => setAdding(false)}>
              Cancel
            </Button>
            <Button type="submit" variant="primary" disabled={!source.trim()}>
              Add
            </Button>
          </div>
        </form>
      </Dialog>
      <ConfirmDialog
        open={!!removing}
        onOpenChange={(o) => !o && setRemoving(null)}
        title={`Remove ${removing?.name ?? ""}?`}
        description="Its plugins disappear from Browse. Installed plugins from it may stop updating."
        confirmLabel="Remove"
        danger
        onConfirm={async () => {
          if (!removing) return;
          await runAction("Couldn't remove", () => api.del(`/api/control/marketplaces/${encodeURIComponent(removing.name)}`), `${removing.name} removed`);
          await qc.invalidateQueries({ queryKey: ["control"] });
        }}
      />
    </>
  );
}

export default function Plugins() {
  const { params, go } = useControlNav();
  const raw = params.get("tab");
  const tab = raw === "browse" || raw === "marketplaces" ? raw : "installed";
  return (
    <>
      <PageHeader
        title="Plugins"
        description="Add commands, agents, skills, hooks and MCP servers in one step. Changes apply to new sessions; idle sessions reload automatically."
        actions={
          <Segmented
            label="Show"
            value={tab}
            onChange={(t) => go("plugins", { extra: t === "installed" ? {} : { tab: t }, replace: true })}
            options={[
              { value: "installed", label: "Installed" },
              { value: "browse", label: "Browse" },
              { value: "marketplaces", label: "Marketplaces" },
            ]}
          />
        }
      />
      {tab === "installed" && <Installed />}
      {tab === "browse" && <Browse />}
      {tab === "marketplaces" && <Marketplaces />}
    </>
  );
}
