"use client";

// Data hooks for the Control Center. Every query lives under ["control", …] so a server
// `config_changed` frame can refresh whatever is on screen.

import { useMutation, useQuery, useQueryClient, type QueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { ApiError, api, qs } from "@/lib/api";
import { errorMessage, toast } from "@/lib/toast";
import { socket } from "@/lib/ws";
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
  useEffect(() => {
    const onConfig = () => qc.invalidateQueries({ queryKey: ["control"] });
    const onJob = (job: JobInfo) => {
      qc.setQueryData<{ jobs: JobInfo[] }>(key("jobs"), (old) => {
        const jobs = old?.jobs ?? [];
        const i = jobs.findIndex((j) => j.id === job.id);
        return { jobs: i < 0 ? [job, ...jobs] : jobs.map((j) => (j.id === job.id ? job : j)) };
      });
      if (job.status !== "running") {
        qc.invalidateQueries({ queryKey: ["control"], predicate: (q) => q.queryKey[1] !== "jobs" });
      }
    };
    socket.configListeners.add(onConfig);
    socket.jobListeners.add(onJob);
    return () => {
      socket.configListeners.delete(onConfig);
      socket.jobListeners.delete(onJob);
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

async function patchSettings(scope: Scope, project: string | null, baseHash: string | null, ops: PatchOp[]) {
  return api.patch<SavedSettings>(`/api/control/settings/${scope}${projectQuery(project)}`, { baseHash, ops });
}

async function replaceSettings(scope: Scope, project: string | null, baseHash: string, content: string) {
  return api.put<SavedSettings>(`/api/control/settings/${scope}${projectQuery(project)}`, { baseHash, content });
}

export interface SaveOptions {
  /** Toast title, e.g. "Rule added". */
  label: string;
  /** No toast on success. */
  quiet?: boolean;
  /** Ops computed from the current file (not pure intent): never re-apply on a conflict. */
  noRetry?: boolean;
}

/**
 * Applies JSON-pointer ops to one settings file. On a 409 (someone else wrote the file) the ops
 * are re-applied once on the fresh content: they express intent, so the other change is kept.
 * Success toasts offer Undo, which restores the exact previous file.
 */
export function useSettingsSave(project: string | null) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: async ({ scope, ops, opts }: { scope: Scope; ops: PatchOp[]; opts: SaveOptions }) => {
      const view = qc.getQueryData<SettingsView>(key("settings", project));
      let before = settingsFile(view, scope);
      try {
        return { saved: await patchSettings(scope, project, before?.hash ?? null, ops), before };
      } catch (e) {
        if (!(e instanceof ApiError) || e.status !== 409) throw e;
        if (opts.noRetry) {
          void qc.invalidateQueries({ queryKey: ["control"] });
          throw new ApiError(409, "changed_elsewhere", "The settings file changed in the meantime. It has been reloaded — please try again.");
        }
        const fresh = await api.get<SettingsView>(`/api/control/settings${projectQuery(project)}`);
        qc.setQueryData(key("settings", project), fresh);
        before = settingsFile(fresh, scope);
        return { saved: await patchSettings(scope, project, before?.hash ?? null, ops), before };
      }
    },
    onSuccess: ({ saved, before }, { scope, opts }) => {
      void qc.invalidateQueries({ queryKey: ["control"] });
      if (opts.quiet) return;
      toast.success(opts.label, {
        description: saved.validated ? undefined : "Saved as TOML. Codex couldn't check these settings.",
        action: {
          label: "Undo",
          run: async () => {
            try {
              await replaceSettings(scope, project, saved.file.hash, before?.content ?? "");
              await qc.invalidateQueries({ queryKey: ["control"] });
              toast.info("Change undone");
            } catch (e) {
              toast.error("Couldn't undo", errorMessage(e));
            }
          },
        },
      });
    },
    onError: (e) => toast.error("Couldn't save", errorMessage(e)),
  });
}

/** Saves the raw file text (the file editor). 409s are returned to the caller to resolve. */
export function useSettingsReplace(project: string | null) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ scope, baseHash, content }: { scope: Scope; baseHash: string; content: string }) =>
      replaceSettings(scope, project, baseHash, content),
    onSuccess: () => qc.invalidateQueries({ queryKey: ["control"] }),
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

export const useUsageHistory = (by: "day" | "project" | "model", since: string) =>
  useQuery({
    queryKey: key("usage-history", by, since),
    queryFn: () => api.get<{ rows: UsageRow[] }>(`/api/control/usage/history${qs({ by, since })}`),
  });

export const useAutoMode = () =>
  useQuery({ queryKey: key("auto-mode"), queryFn: () => api.get<{ config: Record<string, string[]>; defaults: Record<string, string[]> }>("/api/control/auto-mode") });

export const useAccount = () =>
  useQuery({ queryKey: key("account"), queryFn: () => api.get<Record<string, unknown>>("/api/control/account"), staleTime: 60_000 });

export const useBackground = () =>
  useQuery({ queryKey: key("background"), queryFn: () => api.get<unknown>("/api/control/background"), refetchInterval: 15_000 });

export const useJobs = () => useQuery({ queryKey: key("jobs"), queryFn: () => api.get<{ jobs: JobInfo[] }>("/api/control/jobs") });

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
    queryFn: () => api.get<{ installed: Plugin[]; available: CatalogPlugin[] }>(`/api/control/plugins${qs({ available: available || undefined })}`),
    // The full catalog is large (thousands of plugins); keep it around.
    staleTime: available ? 10 * 60_000 : 30_000,
  });

export const useMarketplaces = () =>
  useQuery({ queryKey: key("marketplaces"), queryFn: () => api.get<{ marketplaces: unknown }>("/api/control/marketplaces") });

// ---------- files (agents, skills, commands, styles, memory, rules) ----------

export const useResources = (kind: ResourceKind, project: string | null) =>
  useQuery({
    queryKey: key("resources", kind, project),
    queryFn: () => api.get<{ items: ResourceItem[] }>(`/api/control/resources${projectQuery(project, { kind })}`),
  });

export const useResource = (path: string | null) =>
  useQuery({
    queryKey: key("resource", path),
    queryFn: () => api.get<ResourceContent>(`/api/control/resources/item${qs({ path: path ?? undefined })}`),
    enabled: !!path,
  });

export async function saveResource(qc: QueryClient, path: string, baseHash: string, content: string) {
  const saved = await api.put<ResourceContent>("/api/control/resources/item", { path, baseHash, content });
  qc.setQueryData(key("resource", path), saved);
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
