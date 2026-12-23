import { useRef, useState } from "react";
import { ASTRA, NEON, isDirectSpecialist, teamForTurn } from "@/lib/agent-team";
import { effortsFor } from "@/lib/codex";
import type { ModelInfo, TeamCatalog, TeamOptions } from "@/lib/types";

type Executor = NonNullable<TeamOptions["workspace"]>;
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
  const [override, setOverride] = useState<Executor | null>(null);
  const claimed = useRef<Executor | null>(null);
  const google = settings.google;
  const gpt = catalog.filter((m) => isDirectSpecialist(m.value) && m.value.startsWith("gpt-") &&
    (!m.resolvedModel || m.resolvedModel === m.value) &&
    (m.value !== ASTRA || effortsFor(m).some((e) => reservedEfforts.includes(e.value))));
  const antigravity = (google?.models ?? []).filter((m) => !m.value.startsWith("gpt-") && isDirectSpecialist(m.value));
  const models = [...antigravity, ...gpt];
  const choice = override ?? selected ?? defaultExecutor;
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
  const defaultSelected = !override && !selected;
  const error = unavailable(choice.model)
    ? `${label} is unavailable. Choose an available executor or refresh ExUI.`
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
      if (effort) setOverride({ model: id, effort });
      return;
    }
    setOverride(null);
    setSelected({ model: id, effort: id.startsWith("gpt-") && efforts.some((e) => e.value === "medium") ? "medium" : null });
  };
  const reset = () => {
    setOverride(null);
    setSelected(undefined);
  };
  const tune = (effort: string | null) => {
    if (routedThroughAntigravity || (effort && !effortsFor(model).some((e) => e.value === effort))) return;
    if (choice.model === ASTRA) {
      if (effort && reservedEfforts.includes(effort)) setOverride({ ...choice, effort });
    } else setSelected({ ...choice, effort });
  };
  const forTurn = (team: TeamOptions | null, text: string, hasImages = false): TeamOptions | undefined => {
    const options = teamForTurn(team, text, hasImages);
    if (!options) return undefined;
    if (status) throw new Error(status);
    if (override) {
      // The composer and Edit & resend can submit concurrently.
      if (claimed.current === override) throw new Error("Astra was already selected for another message. Choose it again to send.");
      claimed.current = override;
    }
    return { ...options, workspace: choice };
  };
  // A late acknowledgement must not reset a newer selection.
  const clearOverride = () => setOverride((current) => current === override ? null : current);
  return {
    models, model, id: choice.model, label, routedThroughAntigravity, defaultSelected, status, unavailable,
    effort: choice.effort, levels, choose, reset, tune, forTurn, clearOverride,
  };
}
