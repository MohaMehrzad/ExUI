import { useState } from "react";
import { ASTRA, NEON, type Executor, isDirectSpecialist, teamForTurn } from "@/lib/agent-team";
import { effortsFor } from "@/lib/codex";
import type { ModelInfo, TeamCatalog, TeamOptions } from "@/lib/types";

const defaultExecutor: Executor = { model: NEON, effort: null };
const reservedEfforts = ["xhigh", "max", "ultra", "persistent"];

interface ExecutorSettings {
  preferred?: Executor;
  save?(workspace: Executor | undefined): void;
  google?: TeamCatalog["google"];
  loading?: boolean;
  catalogFailed?: boolean;
}

export function useTeamExecutor(catalog: ModelInfo[] = [], settings: ExecutorSettings = {}) {
  const [local, setLocal] = useState<Executor>();
  const selected = settings.save ? settings.preferred : settings.preferred ?? local;
  const setSelected = settings.save ?? setLocal;
  const google = settings.google;
  const gpt = catalog.filter((m) => isDirectSpecialist(m.value) && m.value.startsWith("gpt-") &&
    (!m.resolvedModel || m.resolvedModel === m.value) &&
    (m.value !== ASTRA || effortsFor(m).some((e) => reservedEfforts.includes(e.value))));
  const antigravity = (google?.models ?? []).filter((m) => !m.value.startsWith("gpt-") && isDirectSpecialist(m.value));
  const models = [...antigravity, ...gpt];
  const choice = selected ?? defaultExecutor;
  const routedThroughAntigravity = !choice.model.startsWith("gpt-");
  const model = models.find((m) => m.value === choice.model);
  const levels = model?.value === ASTRA ? reservedEfforts : undefined;
  const unavailable = (id: string) => {
    if (id.startsWith("gpt-")) return !gpt.some((m) => m.value === id);
    const quota = id.startsWith("claude-") ? google?.claudeLimits : google?.limits;
    return !!google?.error || !!settings.catalogFailed || quota?.some((window) => window.remaining === 0) ||
      !antigravity.some((m) => m.value === id);
  };
  const label = model?.displayName || (choice.model === NEON ? "Neon XHigh" : choice.model);
  const defaultSelected = !selected;
  const error = unavailable(choice.model)
    ? `${label} is unavailable. Choose an available executor or refresh ExUI.`
    : levels && (!choice.effort || !levels.includes(choice.effort))
      ? "Choose Extra high or above for Astra 6.3 before sending."
      : choice.effort && !effortsFor(model).some((e) => e.value === choice.effort)
        ? `${label} no longer offers ${choice.effort} effort. Choose an available effort before sending.`
        : null;
  const status = routedThroughAntigravity && settings.loading ? "Checking Antigravity availability…" : error;

  const choose = (id: string) => {
    const entry = models.find((m) => m.value === id);
    if (!entry || unavailable(id)) return;
    const efforts = effortsFor(entry);
    if (id === ASTRA) {
      const effort = reservedEfforts.find((value) => efforts.some((e) => e.value === value));
      if (effort) setSelected({ model: id, effort });
      return;
    }
    setSelected({ model: id, effort: id.startsWith("gpt-") && efforts.some((e) => e.value === "medium") ? "medium" : null });
  };
  const reset = () => {
    setSelected(undefined);
  };
  const tune = (effort: string | null) => {
    if (routedThroughAntigravity || (effort && !effortsFor(model).some((e) => e.value === effort))) return;
    if (choice.model === ASTRA) {
      if (effort && reservedEfforts.includes(effort)) setSelected({ ...choice, effort });
    } else setSelected({ ...choice, effort });
  };
  const forTurn = (team: TeamOptions | null, text: string, hasImages = false): TeamOptions | undefined => {
    const options = teamForTurn(team, text, hasImages);
    if (!options) return undefined;
    if (status) throw new Error(status);
    return { ...options, workspace: choice };
  };
  return {
    models, model, id: choice.model, label, routedThroughAntigravity, defaultSelected, status, unavailable,
    effort: choice.effort, levels, choose, reset, tune, forTurn,
  };
}
