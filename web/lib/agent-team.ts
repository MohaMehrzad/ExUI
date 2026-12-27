import { useSyncExternalStore } from "react";
import { readStorage } from "@/lib/client-values";
import { teamRole } from "@/lib/team-roles";
import type { TeamOptions } from "@/lib/types";

export const ASTRA = "gpt-6.3-astra";
export const NEON = "gemini-4-neon-xhigh";
// Used only after a user opens the team editor. Missing settings still mean solo.
export const teamDefaults: TeamOptions = { lead: "neon", limit: 6, workers: [], shareMentions: false };
export const leadLabels = { astra: "Astra 6.3", neon: "Neon XHigh" } as const;
// Mirrors Transport::for_model. The server also requires an exact catalog match.
const specialistId = /^(?:gpt|gemini|claude-opus|claude-sonnet)-[\w.-]{1,120}$/;
export function isComposite(id: string) {
  return !id.startsWith("gpt-") && (id.startsWith("gemini-pro-orchestrator") || id.toLowerCase().split(/[-_.]/).includes("orchestrator"));
}

export function isDirectSpecialist(id: string) {
  return specialistId.test(id) && !isComposite(id);
}

export function withWorkers(value: TeamOptions, workers: string[]): TeamOptions {
  const next = { ...value, workers };
  if (value.efforts) {
    const efforts = Object.entries(value.efforts).filter(([id]) => workers.includes(id));
    if (efforts.length) next.efforts = Object.fromEntries(efforts);
    else delete next.efforts;
  }
  return next;
}

/** Promote a pinned specialist without silently dropping a team member. */
export function switchTeamLead(current: TeamOptions, lead: TeamOptions["lead"]): TeamOptions {
  if (current.lead === lead) return current;
  const promoted = lead === "astra" ? ASTRA : NEON;
  const previous = lead === "astra" ? NEON : ASTRA;
  const next = withWorkers(current, current.workers.map((model) => model === promoted ? previous : model));
  next.lead = lead;
  if (lead !== "neon") delete next.fallback;
  return next;
}

export function parseTeam(raw: string | null): TeamOptions | null {
  if (!raw) return null;
  try {
    const value = JSON.parse(raw) as TeamOptions | null;
    if (!value || (value.lead !== "astra" && value.lead !== "neon") || typeof value.shareMentions !== "boolean") return null;
    const { lead, limit, workers, shareMentions } = value;
    if (!Number.isInteger(limit) || limit < 1 || limit > 6 || !Array.isArray(workers) || workers.length > limit) return null;
    if (new Set(workers).size !== workers.length || workers.some((id) => typeof id !== "string" || !specialistId.test(id) || id === (lead === "astra" ? ASTRA : NEON))) return null;
    const next: TeamOptions = { lead, limit, workers, shareMentions };
    const w = value.workspace;
    if (w && typeof w.model === "string" && isDirectSpecialist(w.model)) {
      if (w.model.startsWith("gpt-")) {
        if (w.effort === null || (typeof w.effort === "string" && /^[a-z][a-z0-9_-]{0,63}$/.test(w.effort))) {
          next.workspace = { model: w.model, effort: w.effort };
        }
      } else if (w.effort == null) {
        next.workspace = { model: w.model, effort: null };
      }
    }
    const { efforts, roleIds, fallback, shareChanges, maxCalls } = value;
    if (efforts !== undefined) {
      if (!efforts || Array.isArray(efforts) || typeof efforts !== "object") return null;
      if (Object.entries(efforts).some(([key, level]) => !workers.includes(key) || !key.startsWith("gpt-") ||
        typeof level !== "string" || !/^[a-z][a-z0-9_-]{0,63}$/.test(level))) return null;
      next.efforts = efforts;
    }
    if (roleIds !== undefined) {
      if (!Array.isArray(roleIds) || roleIds.length > limit || (workers.length && roleIds.length) ||
        new Set(roleIds).size !== roleIds.length || roleIds.some((id) => typeof id !== "string" || !teamRole(id))) return null;
      next.roleIds = roleIds;
    }
    if (fallback !== undefined) {
      if (typeof fallback !== "boolean" || (fallback && (lead !== "neon" || workers.length))) return null;
      next.fallback = fallback;
    }
    if (shareChanges !== undefined) {
      if (typeof shareChanges !== "boolean") return null;
      next.shareChanges = shareChanges;
    }
    if (maxCalls !== undefined) {
      if (!Number.isInteger(maxCalls) || maxCalls < Math.max(6, limit + 2) || maxCalls > 32) return null;
      next.maxCalls = maxCalls;
    }
    return next;
  } catch {
    return null;
  }
}

// Keep a user selection working in the current tab if storage is blocked.
// Only model choices are stored, never requests, reports or credentials.
const temporary = new Map<string, string>();
const keyFor = (id: string) => `exui-agent-team-v1:${id}`;
function subscribe(callback: () => void) {
  window.addEventListener("storage", callback);
  window.addEventListener("exui-team", callback);
  return () => {
    window.removeEventListener("storage", callback);
    window.removeEventListener("exui-team", callback);
  };
}

export function rememberTeam(id: string, value: TeamOptions | null) {
  const key = keyFor(id);
  const raw = JSON.stringify(value);
  try {
    if (value) localStorage.setItem(key, raw);
    else localStorage.removeItem(key);
    temporary.delete(key);
  } catch {
    temporary.set(key, raw);
  }
  window.dispatchEvent(new Event("exui-team"));
}

export function useTeamSettings(id = "home") {
  const key = keyFor(id);
  const raw = useSyncExternalStore(subscribe, () => temporary.get(key) ?? readStorage(key), () => null);
  return { team: parseTeam(raw), selectTeam: (choice: TeamOptions | null) => rememberTeam(id, choice) };
}

// A native transcript model (often Astra) is not a user choice in the ExUI
// picker. Only restore choices made here, independently of the team roster.
const soloKey = (id: string) => `exui-solo-model-v1:${id}`;

export type Executor = NonNullable<TeamOptions["workspace"]>;

export function nativeSoloModel(choice: Executor | null) {
  return choice?.model.startsWith("gpt-") && choice.model !== ASTRA ? choice.model : null;
}

export function rememberSolo(id: string, workspace: Executor | null, explicitEffort = workspace?.model === ASTRA) {
  const key = soloKey(id);
  // An old plain model ID inherits the native effort. An explicit Default
  // must override any previous effort still recorded in the transcript.
  const choice = workspace && isDirectSpecialist(workspace.model)
    ? explicitEffort && workspace.model.startsWith("gpt-")
      ? JSON.stringify({ model: workspace.model, effort: workspace.effort })
      : workspace.model
    : "";
  try {
    if (choice) localStorage.setItem(key, choice);
    else localStorage.removeItem(key);
    temporary.delete(key);
  } catch {
    temporary.set(key, choice);
  }
  window.dispatchEvent(new Event("exui-team"));
}

export function useSoloPreference(id: string): { choice: Executor | null; explicitEffort: boolean } {
  const key = soloKey(id);
  const value = useSyncExternalStore(subscribe, () => temporary.get(key) ?? readStorage(key), () => null);
  if (!value) return { choice: null, explicitEffort: false };
  if (isDirectSpecialist(value)) return { choice: { model: value, effort: null }, explicitEffort: false };
  try {
    const saved = JSON.parse(value);
    if (typeof saved?.model === "string" && saved.model.startsWith("gpt-") && isDirectSpecialist(saved.model)) {
      const effort = typeof saved.effort === "string" ? saved.effort : null;
      return { choice: { model: saved.model, effort }, explicitEffort: true };
    }
  } catch {
    // Ignore corrupt preferences.
  }
  return { choice: null, explicitEffort: false };
}

export function useSoloModel(id: string): Executor | null {
  return useSoloPreference(id).choice;
}

export function directChat(model: string, effort: string | null = null): TeamOptions {
  return { lead: "neon", limit: 1, workers: [], shareMentions: false,
    workspaceOnly: true, directChat: true, workspace: { model, effort } };
}

/** Native commands keep their existing workspace semantics. */
export function teamForTurn(team: TeamOptions | null, text: string, hasImages = false): TeamOptions | undefined {
  if (!team || /^\/(?:compact|review)(?:\s|$)/.test(text.trim())) return undefined;
  if (!text.trim() && !hasImages) throw new Error("Add a text request or attach an image first.");
  if (team.workers.some(isComposite)) throw new Error("Open Agent team and replace the Google Orchestrator preset with a direct model.");
  return team;
}
