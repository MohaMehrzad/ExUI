import { useEffect, useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { ASTRA, directChat, nativeSoloModel, rememberSolo, rememberTeam, useSoloPreference, useTeamSettings } from "@/lib/agent-team";
import { api } from "@/lib/api";
import { effortsFor, modelFor } from "@/lib/codex";
import { useTeamCatalog } from "@/lib/control/queries";
import { useTeamExecutor } from "@/lib/team-executor";
import type { ModelInfo, TeamCatalog, TeamOptions } from "@/lib/types";

// Solo and team have separate preferences. Ordinary GPT models keep native
// controls. Antigravity and Astra use an explicit per-message route.
export function useComposerModel(id: string, enabled: boolean, models: ModelInfo[] | undefined, single = true, liveModel?: string | null, refreshModels?: () => void) {
  const { team: savedTeam, selectTeam: saveTeam } = useTeamSettings(id);
  const team = enabled ? savedTeam : null;
  const { choice: solo, explicitEffort } = useSoloPreference(id);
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
  const scoped = enabled && single;
  const combined = scoped && (!!team || (!!solo && !solo.model.startsWith("gpt-")) || google?.installed !== false);
  const revision = useRef(0);
  const pending = useRef(0);
  const [changingSettings, setChangingSettings] = useState(false);
  // Keep the draft editable. Do not route it using the previous provider while the Mac
  // is acknowledging a new model, effort or permission setting.
  const applySetting = async (apply: () => Promise<void> | void) => {
    const result = apply();
    if (!result) return;
    pending.current++;
    setChangingSettings(true);
    try {
      await result;
    } finally {
      pending.current--;
      if (pending.current === 0) setChangingSettings(false);
    }
  };
  useEffect(() => () => { revision.current++; }, [id, scoped, combined, team?.lead, solo?.model, solo?.effort, explicitEffort]);
  const selectTeam = (value: TeamOptions | null) => {
    revision.current++;
    saveTeam(value);
  };
  const selected = useTeamExecutor(models, {
    preferred: team ? team.workspace : solo ?? undefined,
    save: (workspace) => team ? selectTeam({ ...team, workspace }) : rememberSolo(id, workspace ?? null),
    google: google?.models.length ? google : preview.data ?? google,
    loading: checking, catalogFailed: catalog.isError || !!google?.error,
  });
  const executor = {
    ...selected,
    checking,
    reset: () => { revision.current++; selected.reset(); },
    refresh: () => { void catalog.refetch(); refreshModels?.(); },
    discoveryFailed: !!google?.error || catalog.isError,
  };
  const native = !combined || (!team && !selected.routedThroughAntigravity && selected.id !== ASTRA);
  const choose = async (model: string, setNative: (value: string) => Promise<void> | void) => {
    const request = ++revision.current;
    if (!combined || (!team && model.startsWith("gpt-") && model !== ASTRA)) {
      await applySetting(() => setNative(model));
      if (request !== revision.current) return;
    }
    if (combined) executor.choose(model);
    else if (scoped) rememberSolo(id, model ? { model, effort: null } : null);
  };
  const nativeChoice = scoped && !team ? (combined ? nativeSoloModel(solo) : solo?.model ?? null) : null;
  const tuneNative = async (model: string | undefined, effort: string | null, apply: () => Promise<void> | void) => {
    const request = ++revision.current;
    await applySetting(apply);
    // A chat opened from disk can show an inherited model without a saved pick.
    // Only commit the user's explicit choice after the control request succeeds.
    if (request === revision.current && scoped && !team && model?.startsWith("gpt-") && (!nativeChoice || nativeChoice === model)) {
      rememberSolo(id, { model, effort }, true);
    }
  };
  const forTurn = (text: string, images = false): TeamOptions | undefined => {
    if (pending.current || changingSettings) throw new Error("Wait for your settings to finish applying before sending.");
    if (!combined) {
      if (nativeChoice) {
        const active = modelFor(models ?? [], nativeChoice);
        if (!active || (solo?.effort && !effortsFor(active).some((choice) => choice.value === solo.effort))) {
          throw new Error("The saved model or effort isn't available yet. Refresh or choose a supported model and effort before sending.");
        }
      }
      if (nativeChoice && liveModel !== undefined && liveModel !== nativeChoice) {
        throw new Error("The running Codex session changed models. Select the model again before sending.");
      }
      return undefined;
    }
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
    return executor.forTurn(team ?? directChat(executor.id), text, images);
  };
  const inherit = (next: string) => {
    if (team) rememberTeam(next, team);
    if (scoped) rememberSolo(next, solo, explicitEffort);
  };
  return {
    team, selectTeam, applySetting, changingSettings, nativeSolo: nativeChoice, combined, native, executor, choose, tuneNative, forTurn, inherit,
    nativeEffort: nativeChoice && explicitEffort ? solo?.effort : undefined,
    menu: combined ? executor : undefined,
    models: combined ? executor.models : models,
  };
}

/** A Changes request keeps the validated executor and its solo/team origin, without dispatching advisors. */
export function changesModel(route?: TeamOptions): TeamOptions | undefined {
  if (!route || route.directChat) return route;
  return { lead: route.lead, limit: 1, workers: [], shareMentions: false, workspaceOnly: true, workspace: route.workspace };
}
