"use client";

// Data hooks for the Control Center. Every query lives under ["control", …] so a server
// `config_changed` frame can refresh whatever is on screen.

import { useMutation, useQuery, useQueryClient, type QueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { ApiError, api, qs } from "@/lib/api";
import { errorMessage, toast } from "@/lib/toast";
import { socket } from "@/lib/ws";
import { refreshHealth } from "@/lib/queries";
import { latestUsage, usageKey, usageWindows, USAGE_POLL_MS } from "@/lib/usage";
import type {
  AuditEntry,
  Capability,
  HistoryEntry,
  JobInfo,
  McpServer,
  PatchOp,
  ResourceContent,
  ResourceItem,
  ResourceKind,
  SavedSettings,
  Scope,
  SettingsFile,
  SettingsView,
  TeamCatalog,
  UsageRow,
} from "@/lib/types";

/** `get_settings` as Codex reports it. */
export interface CliSettings {
  effective: Record<string, unknown>;
  sources: { source: string; settings: Record<string, unknown> }[];
  applied?: Record<string, unknown>;
  errors?: unknown[];
}

export interface PermissionRule {
  behavior: "allow" | "ask" | "deny";
  source: string;
  rule: string;
  description?: { prefix?: string; emphasis?: string };
  editability?: string;
}

export interface HookEvent {
  name: string;
  summary: string;
  supportsMatcher: boolean;
  hookCount?: number;
}

export interface HookEntry {
  event: string;
  matcher: string;
  source: string;
  sourceLabel?: string;
  type: string;
  displayText?: string;
  commandText?: string;
  timeout?: number | null;
  editable?: { matcher?: string; config?: Record<string, unknown> } | null;
}

export interface ModelInfo {
  value: string;
  resolvedModel?: string;
  displayName: string;
  description?: string;
  isDefault?: boolean;
  defaultReasoningEffort?: string | null;
  supportsEffort?: boolean;
  supportedEffortLevels?: string[];
  supportsFastMode?: boolean;
  supportsAutoMode?: boolean;
}

export interface RateWindow {
  observedAt?: number;
  utilization: number | null;
  resets_at: number | null;
  windowDurationMins?: number | null;
}

export interface UsageReply {
  observedAt?: number;
  refreshFailed?: boolean;
  subscription_type?: string | null;
  rate_limits_available?: boolean;
  rate_limits?: Record<string, RateWindow | null>;
  session?: Record<string, unknown>;
}

export interface Plugin {
  id: string;
  name?: string;
  version?: string;
  scope?: string;
  enabled?: boolean;
  description?: string;
  [key: string]: unknown;
}

export interface CatalogPlugin {
  pluginId: string;
  name: string;
  description?: string;
  marketplaceName?: string;
  version?: string;
  installCount?: number;
  [key: string]: unknown;
}

const key = (...parts: unknown[]) => ["control", ...parts];

// ---------- scope ("Applies to") ----------

/** URL-encoded project query (empty for "All projects"). */
export function projectQuery(project: string | null, extra: Record<string, string | number | boolean | undefined> = {}) {
  return qs({ project: project ?? undefined, ...extra });
}

// ---------- live updates ----------

/** Refreshes Control Center data when the server says it changed; tracks jobs. */
export function useControlEvents() {
  const qc = useQueryClient();
  // Background jobs outlive the dialog or section that started them.
  useJobs();
  useEffect(() => {
    const onConfig = () => qc.invalidateQueries({ queryKey: ["control"] });
    const onJob = (job: JobInfo) => { recordJob(qc, job); };
    const onHello = () => { void qc.invalidateQueries({ queryKey: jobKey }); };
    socket.helloListeners.add(onHello);
    socket.configListeners.add(onConfig);
    socket.jobListeners.add(onJob);
    return () => {
      socket.configListeners.delete(onConfig);
      socket.jobListeners.delete(onJob);
      socket.helloListeners.delete(onHello);
    };
  }, [qc]);
}

// ---------- settings ----------

export function useSettings(project: string | null) {
  return useQuery({
    queryKey: key("settings", project),
    queryFn: () => api.get<SettingsView>(`/api/control/settings${projectQuery(project)}`),
  });
}

export function settingsFile(view: SettingsView | undefined, scope: Scope): SettingsFile | undefined {
  return view?.files.find((f) => f.scope === scope);
}

/** Effective (merged) settings as Codex sees them, falling back to our own merge. */
export function effectiveSettings(view: SettingsView | undefined): Record<string, unknown> {
  const cli = view?.cli as CliSettings | undefined;
  if (cli?.effective) return cli.effective;
  const out: Record<string, unknown> = {};
  for (const scope of ["user", "project"] as Scope[]) Object.assign(out, settingsFile(view, scope)?.value ?? {});
  return out;
}

/** Where an effective top-level key comes from (the highest-precedence source that sets it). */
export function settingSource(view: SettingsView | undefined, path: string[]): string | null {
  const cli = view?.cli as CliSettings | undefined;
  const sources = cli?.sources ?? [];
  let found: string | null = null;
  for (const s of sources) {
    let cur: unknown = s.settings;
    for (const p of path) cur = cur && typeof cur === "object" ? (cur as Record<string, unknown>)[p] : undefined;
    if (cur !== undefined) found = s.source;
  }
  return found;
}

async function patchSettings(scope: Scope, project: string | null, baseHash: string, ops: PatchOp[]) {
  return api.patch<SavedSettings>(`/api/control/settings/${scope}${projectQuery(project)}`, { baseHash, ops });
}

async function replaceSettings(scope: Scope, project: string | null, baseHash: string, content: string) {
  return api.put<SavedSettings>(`/api/control/settings/${scope}${projectQuery(project)}`, { baseHash, content });
}

interface SettingsChange {
  project: string | null;
  before: SettingsFile | undefined;
  baseHash?: string;
  ops: PatchOp[];
  label: string;
}

async function acceptSettings(qc: QueryClient, project: string | null, file: SettingsFile, previous: string) {
  const queryKey = key("settings", project);
  await qc.cancelQueries({ queryKey });
  qc.setQueryData<SettingsView>(queryKey, (view) => {
    if (!view || settingsFile(view, file.scope)?.hash !== previous) return view;
    return { ...view, files: view.files.map((f) => f.scope === file.scope ? file : f) };
  });
  await qc.invalidateQueries({ queryKey: ["control"] });
}

/** Pin the rendered file to the mutation. A freshly cached revision may
 * already include changes the submitted list or map hasn't seen. */
export function useSettingsSave() {
  const qc = useQueryClient();
  return useMutation({
    retry: false,
    mutationFn: async ({ project, before, baseHash, ops }: SettingsChange) => {
      if (!before) throw new Error("Load this settings file before saving.");
      if (baseHash != null && before.hash !== baseHash) {
        throw new ApiError(409, "changed_elsewhere", "This file changed. Review the latest values before saving.");
      }
      const saved = await patchSettings(before.scope, project, before.hash, ops);
      return { saved, before };
    },
    onSuccess: async ({ saved, before }, { project, label }) => {
      await acceptSettings(qc, project, saved.file, before.hash);
      toast.success(label, {
        description: saved.validated ? undefined : "Saved as TOML. Codex couldn't check these settings.",
        action: {
          label: "Undo",
          run: async () => {
            try {
              const undone = await replaceSettings(before.scope, project, saved.file.hash, before.content ?? "");
              await acceptSettings(qc, project, undone.file, saved.file.hash);
              toast.info("Change undone");
            } catch (e) {
              toast.error("Couldn't undo", errorMessage(e));
            }
          },
        },
      });
    },
    onError: (e) => {
      if (e instanceof ApiError && e.status === 409) {
        void qc.invalidateQueries({ queryKey: ["control"] });
        toast.error("Settings changed elsewhere", "Nothing was overwritten. Review the updated file before trying again.");
      } else toast.error("Couldn't save", errorMessage(e));
    },
  });
}

/** Saves the raw file text. Conflicts require a separate explicit decision. */
export function useSettingsReplace() {
  const qc = useQueryClient();
  return useMutation({
    retry: false,
    mutationFn: ({ project, scope, baseHash, content }: { project: string | null; scope: Scope; baseHash: string; content: string }) =>
      replaceSettings(scope, project, baseHash, content),
    onSuccess: (saved, { project, baseHash }) => acceptSettings(qc, project, saved.file, baseHash),
  });
}

export function useSettingsHistory(scope: Scope, project: string | null, enabled: boolean) {
  return useQuery({
    queryKey: key("settings-history", scope, project),
    queryFn: () => api.get<{ path: string; versions: HistoryEntry[] }>(`/api/control/settings/${scope}/history${projectQuery(project)}`),
    enabled,
  });
}

export function fetchSettingsVersion(scope: Scope, project: string | null, id: string) {
  return api.get<{ content: string }>(`/api/control/settings/${scope}/version${projectQuery(project, { id })}`);
}

// ---------- the CLI's own views ----------

function cliView<T>(name: string, path: string, project: string | null, opts: { enabled?: boolean; staleTime?: number } = {}) {
  return {
    queryKey: key(name, project),
    queryFn: () => api.get<T>(`${path}${projectQuery(project)}`),
    retry: 1,
    ...opts,
  };
}

export const usePermissions = (project: string | null) =>
  useQuery(
    cliView<{ state: { rules: PermissionRule[]; workspaceDirectories: string[]; managedOnly?: boolean } }>(
      "permissions",
      "/api/control/permissions",
      project,
    ),
  );

export const useHooks = (project: string | null) =>
  useQuery(cliView<{ events: HookEvent[]; hooks: HookEntry[]; eventCatalog?: HookEvent[] }>("hooks", "/api/control/hooks", project));

export const useModels = (project: string | null = null, enabled = true) =>
  useQuery({ ...cliView<{ models: ModelInfo[]; configuredModel?: string }>("models", "/api/control/models", project, { enabled }), staleTime: 10 * 60_000 });

export const useTeamCatalog = (enabled = true) => useQuery({
  queryKey: ["agent-team"],
  queryFn: () => api.get<TeamCatalog>("/api/control/agent-team"),
  // Keep the picker populated across navigation. Dispatch verifies live availability.
  staleTime: (query) => query.state.data?.google.error ? 0 : 60_000,
  enabled,
  retry: false,
  refetchOnWindowFocus: false,
});

export const useCliInfo = (project: string | null) =>
  useQuery({ ...cliView<Record<string, unknown>>("cli-info", "/api/control/cli-info", project), staleTime: 5 * 60_000 });

export const useCliStatus = (project: string | null) =>
  useQuery(cliView<{ sections: { title: string; rows: { label: string; value: string }[] }[] }>("status", "/api/control/status", project));

export const useMemoryDialog = (project: string | null) =>
  useQuery(cliView<Record<string, unknown>>("memory", "/api/control/memory", project));

export const useContextUsage = (project: string | null, enabled = true) =>
  useQuery(cliView<Record<string, unknown>>("context", "/api/control/context", project, { enabled }));

export const useOutputStyles = (project: string | null) =>
  useQuery(cliView<{ available_output_styles: string[] }>("output-styles", "/api/control/output-styles", project));

export function useUsage({ monitor = false } = {}) {
  const query = useQuery({
    queryKey: usageKey,
    queryFn: async ({ client }) => {
      const reply = await api.get<UsageReply>("/api/control/usage");
      return latestUsage(client.getQueryData<UsageReply>(usageKey), { ...reply, observedAt: reply.observedAt ?? Date.now() });
    },
    refetchOnWindowFocus: "always",
    refetchOnReconnect: "always",
    retry: 1,
  });

  const { data, dataUpdatedAt, refetch } = query;
  const [clock, setClock] = useState(() => Date.now());
  const now = Math.max(clock, dataUpdatedAt);
  const windows = usageWindows(data, now);
  const reset = Math.min(...windows.map((w) => w.reset ?? Infinity));

  // One poll per app shell. Sparse pushes must not postpone checks of the other window.
  useEffect(() => {
    const tick = () => setClock(Date.now());
    if (!monitor) return;
    const timer = setInterval(tick, 10_000);
    const poll = setInterval(() => {
      if (!document.hidden) void refetch({ cancelRefetch: false });
    }, USAGE_POLL_MS);
    document.addEventListener("visibilitychange", tick);
    return () => {
      clearInterval(timer);
      clearInterval(poll);
      document.removeEventListener("visibilitychange", tick);
    };
  }, [monitor, refetch]);

  useEffect(() => {
    const delay = reset - Date.now();
    if (!Number.isFinite(delay) || delay > 2_147_483_647) return;
    const timer = setTimeout(() => {
      setClock(Date.now());
      if (monitor) void refetch({ cancelRefetch: false });
    }, Math.max(0, delay) + 50);
    return () => clearTimeout(timer);
  }, [monitor, reset, refetch]);

  return { ...query, windows, now };
}

export const useUsageHistory = (by: "day" | "project" | "model", since: string, through: string) =>
  useQuery({
    queryKey: key("usage-history", by, since, through),
    queryFn: () => api.get<{ rows: UsageRow[]; sessions: number }>(`/api/control/usage/history${qs({ by, since, through })}`),
  });

export const useAutoMode = () =>
  useQuery({ queryKey: key("auto-mode"), queryFn: () => api.get<{ config: Record<string, string[]>; defaults: Record<string, string[]> }>("/api/control/auto-mode") });

export const useAccount = () =>
  useQuery({ queryKey: key("account"), queryFn: () => api.get<Record<string, unknown>>("/api/control/account"), staleTime: 60_000 });

export const useBackground = () =>
  useQuery({ queryKey: key("background"), queryFn: () => api.get<unknown>("/api/control/background"), refetchInterval: 15_000 });

interface JobList { jobs: JobInfo[] }
const jobKey = key("jobs");

async function completedJob(qc: QueryClient) {
  // Invalidation alone can reuse an unfinished initial fetch. Its old
  // contents could then look fresh for the entire catalog cache lifetime.
  await qc.cancelQueries({
    queryKey: ["control"],
    predicate: (q) => q.queryKey[1] === "plugins" || q.queryKey[1] === "marketplaces",
  });
  await qc.invalidateQueries({ queryKey: ["control"], predicate: (q) => q.queryKey[1] !== "jobs" });
}

/** Socket, HTTP and polling updates can arrive in any order. A job ID never restarts. */
function mergeJobs(previous: JobList | undefined, incoming: JobList): JobList {
  const rows = new Map(previous?.jobs.map((job) => [job.id, job]));
  for (const job of incoming.jobs) {
    const old = rows.get(job.id);
    if (old && old.status !== "running" && (old.finishedAt !== null || job.status === "running")) continue;
    if (old && job.status === "running" && old.log.length > job.log.length) continue;
    rows.set(job.id, job);
  }
  let finished = 0;
  const jobs = [...rows.values()].sort((a, b) => b.startedAt - a.startedAt)
    .filter((job) => job.status === "running" || ++finished <= 30);
  return { jobs };
}

export function recordJob(qc: QueryClient, job: JobInfo, seed = false) {
  const previous = qc.getQueryData<JobList>(jobKey);
  const existing = previous?.jobs.find((row) => row.id === job.id);
  if (existing && ((seed && job.status === "running") ||
    (existing.status !== "running" && existing.finishedAt !== null))) return existing;
  qc.setQueryData(jobKey, mergeJobs(previous, { jobs: [job] }));
  if (job.status !== "running") void completedJob(qc);
  return job;
}

export function useJobs() {
  const qc = useQueryClient();
  return useQuery({
    queryKey: jobKey,
    queryFn: async ({ signal }) => {
      const active = qc.getQueryData<JobList>(jobKey)?.jobs.filter((j) => j.status === "running") ?? [];
      const snapshot = await api.get<JobList>("/api/control/jobs", signal);
      if (signal.aborted) return snapshot;
      const jobs = [...snapshot.jobs];
      // A server restart can clear the in-memory journal. Only mark IDs
      // already running when the request started, never a concurrent start.
      for (const row of active) {
        if (!jobs.some((j) => j.id === row.id)) {
          jobs.push({ ...row, status: "failed", error: "Job status is no longer available. Check the result before retrying." });
        }
      }
      const current = qc.getQueryData<JobList>(jobKey);
      const completions = jobs.filter((job) => job.status !== "running" &&
        !current?.jobs.some((row) => row.id === job.id && row.status !== "running"));
      if (completions.length) {
        void completedJob(qc);
        if (completions.some((j) => j.kind === "cli-update")) void refreshHealth(qc);
      }
      return { jobs };
    },
    structuralSharing: (old, next) => mergeJobs(old as JobList | undefined, next as JobList),
    refetchOnMount: (q) => q.state.data?.jobs.some((j) => j.status === "running") ? "always" : true,
    refetchInterval: (q) => q.state.data?.jobs.some((j) => j.status === "running") ? 2_000 : false,
    refetchIntervalInBackground: true,
  });
}

export const useAudit = (limit = 50) =>
  useQuery({ queryKey: key("audit", limit), queryFn: () => api.get<AuditEntry[]>(`/api/control/audit${qs({ limit })}`) });

/** The remote policy, and what View only allows (the server's own rule, for describing it). */
export const usePolicy = () =>
  useQuery({ queryKey: key("policy"), queryFn: () => api.get<{ policy: "full" | "view"; viewOnlyAllows: Capability[] }>("/api/control/remote-policy") });

// ---------- MCP ----------

export const useMcp = (project: string | null, enabled = true) =>
  useQuery({
    queryKey: key("mcp", project),
    queryFn: () => api.get<{ servers: McpServer[] }>(`/api/control/mcp${projectQuery(project)}`),
    enabled,
    retry: 1,
  });

// ---------- plugins ----------

export const usePlugins = (available: boolean) =>
  useQuery({
    queryKey: key("plugins", available),
    queryFn: ({ signal }) => api.get<{ installed: Plugin[]; available: CatalogPlugin[] }>(`/api/control/plugins${qs({ available: available || undefined })}`, signal),
    // The full catalog is large (thousands of plugins); keep it around.
    staleTime: available ? 10 * 60_000 : 30_000,
  });

export const useMarketplaces = () =>
  useQuery({ queryKey: key("marketplaces"), queryFn: ({ signal }) => api.get<{ marketplaces: unknown }>("/api/control/marketplaces", signal) });

// ---------- files (agents, skills, commands, styles, memory, rules) ----------

export const useResources = (kind: ResourceKind, project: string | null) =>
  useQuery({
    queryKey: key("resources", kind, project),
    refetchOnMount: "always",
    queryFn: () => api.get<{ items: ResourceItem[] }>(`/api/control/resources${projectQuery(project, { kind })}`),
  });

export const useResource = (path: string | null) =>
  useQuery({
    queryKey: key("resource", path),
    queryFn: () => api.get<ResourceContent>(`/api/control/resources/item${qs({ path: path ?? undefined })}`),
    enabled: !!path,
  });

export async function saveResource(qc: QueryClient, path: string, baseHash: string, content: string, project: string | null) {
  const saved = await api.put<ResourceContent>("/api/control/resources/item", { path, baseHash, content, project });
  const queryKey = key("resource", path);
  await qc.cancelQueries({ queryKey });
  qc.setQueryData<ResourceContent>(queryKey, (prior) => prior && prior.hash !== baseHash ? prior : saved);
  void qc.invalidateQueries({ queryKey });
  void qc.invalidateQueries({ queryKey: ["control", "resources"] });
  return saved;
}

/** Shared error-to-toast for one-off actions. */
export async function runAction<T>(label: string, fn: () => Promise<T>, success?: string): Promise<T | undefined> {
  try {
    const out = await fn();
    if (success) toast.success(success);
    return out;
  } catch (e) {
    toast.error(label, errorMessage(e));
    return undefined;
  }
}
