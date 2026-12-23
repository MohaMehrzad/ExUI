import { useQuery } from "@tanstack/react-query";
import { ASTRA, directChat, NEON, rememberSolo, rememberTeam, useSoloModel, useTeamSettings } from "@/lib/agent-team";
import { api } from "@/lib/api";
import { useTeamCatalog } from "@/lib/control/queries";
import { useTeamExecutor } from "@/lib/team-executor";
import type { ModelInfo, TeamCatalog, TeamOptions } from "@/lib/types";

// Solo and team have separate preferences. Ordinary GPT models keep native
// controls. Antigravity and one-shot Astra use an explicit per-message route.
export function useComposerModel(id: string, enabled: boolean, models: ModelInfo[] | undefined, single = true, liveModel?: string | null) {
  const { team: savedTeam, selectTeam } = useTeamSettings(id);
  const team = enabled ? savedTeam : null;
  const solo = useSoloModel(id);
  const catalog = useTeamCatalog(enabled && single);
  const google = catalog.data?.google;
  const preview = useQuery({
    queryKey: ["agent-team-preview"],
    queryFn: () => api.get<TeamCatalog["google"] | null>("/api/control/agent-team?preview=true"),
    enabled: enabled && single && !google?.models.length,
    retry: false,
    refetchOnWindowFocus: false,
  });
  const checking = catalog.isFetching && !google?.models.length;
  const combined = enabled && single && (!!team || !!solo || google?.installed !== false);
  const selected = useTeamExecutor(models, {
    preferred: team ? team.workspace : solo ? { model: solo, effort: null } : undefined,
    save: (workspace) => team ? selectTeam({ ...team, workspace }) : rememberSolo(id, workspace?.model ?? null),
    google: google?.models.length ? google : preview.data ?? google,
    loading: checking, catalogFailed: catalog.isError || !!google?.error,
  });
  const executor = {
    ...selected,
    checking,
    refresh: () => { void catalog.refetch(); },
    discoveryFailed: !!google?.error || catalog.isError,
  };
  const native = !combined || (!team && !executor.routedThroughAntigravity && executor.id !== ASTRA);
  const changeTeam = (choice: TeamOptions | null) => {
    executor.clearOverride();
    selectTeam(choice);
  };
  const choose = async (model: string, setNative: (value: string) => Promise<void> | void) => {
    if (!combined) return setNative(model);
    if (!team && model.startsWith("gpt-") && model !== ASTRA) {
      await setNative(model);
    }
    executor.choose(model);
  };
  const forTurn = (text: string, images = false): TeamOptions | undefined => {
    if (!combined) return undefined;
    if (native) {
      if (executor.status) throw new Error(executor.status);
      if (liveModel !== undefined && liveModel !== executor.id) {
        throw new Error("The running Codex session changed models. Select the model again before sending.");
      }
      return undefined;
    }
    if (!team && /^\/(?:compact|review)(?:\s|$)/.test(text.trim())) {
      throw new Error("Choose a regular GPT model for native Codex commands.");
    }
    const request = executor.forTurn(team ?? directChat(executor.id), text, images);
    if (request) executor.clearOverride();
    return request;
  };
  const inherit = (next: string) => {
    if (team) rememberTeam(next, team);
    if (combined) rememberSolo(next, solo);
  };
  return {
    team, selectTeam: changeTeam, solo, combined, native, executor, choose, forTurn, inherit,
    menu: combined ? executor : undefined,
    models: combined ? executor.models : models,
  };
}

/** Like team shortcuts, Changes uses the routine choice, never a one-shot override. */
export function changesModel(team: TeamOptions | null, solo: string | null, installed: boolean): TeamOptions | undefined {
  if (team) return { lead: team.lead, limit: 1, workers: [], shareMentions: false, workspaceOnly: true, workspace: team.workspace };
  if (solo?.startsWith("gpt-") || (!solo && !installed)) return undefined;
  return { lead: "neon", limit: 1, workers: [], shareMentions: false, workspaceOnly: true,
    workspace: { model: solo ?? NEON, effort: null } };
}
