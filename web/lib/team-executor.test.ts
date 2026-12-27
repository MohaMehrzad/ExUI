import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { ASTRA, NEON, directChat, nativeSoloModel, parseTeam, rememberSolo, rememberTeam, teamDefaults, useSoloModel, useTeamSettings } from "@/lib/agent-team";
import { useTeamExecutor } from "@/lib/team-executor";
import type { TeamCatalog } from "@/lib/types";

const sol = { value: "gpt-6.2-sol", displayName: "Sol", supportedEffortLevels: ["low", "medium", "high"] };
const astra = { value: ASTRA, displayName: "Astra", supportedEffortLevels: ["low", "high", "xhigh", "ultra"] };
const gpt = [astra, sol];
const neon = { value: NEON, displayName: "Neon XHigh" };
const claude = { value: "claude-sonnet-5-5-low", displayName: "Sonnet Low" };
const otherGemini = { value: "gemini-4-neon-high", displayName: "Neon High" };
const google: TeamCatalog["google"] = { installed: true, models: [neon, claude, otherGemini], limits: [], claudeLimits: [], error: null };
const routine = { model: NEON, effort: null };

function useSavedExecutor(id?: string) {
  const { team, selectTeam } = useTeamSettings(id);
  const saved = team ?? teamDefaults;
  const executor = useTeamExecutor(gpt, { google, preferred: saved.workspace, save: (workspace) => selectTeam({ ...saved, workspace }) });
  return { executor, saved };
}

afterEach(() => {
  cleanup();
  localStorage.clear();
});

describe("team workspace", () => {
  it("uses direct Neon XHigh by default regardless of prompt or lead and leaves native commands alone", () => {
    const { result } = renderHook(() => useTeamExecutor(gpt, { google }));
    const team = { ...teamDefaults, lead: "astra" as const };
    for (const text of ["thanks", "fix @note", "architecture migration\n".repeat(30)]) {
      expect(result.current.forTurn(team, text)).toEqual({ ...team, workspace: routine });
    }
    expect(result.current.defaultSelected).toBe(true);
    expect(result.current.routedThroughAntigravity).toBe(true);
    expect(result.current.forTurn(team, "/review")).toBeUndefined();
    expect(result.current.forTurn(null, "solo")).toBeUndefined();
  });

  it("keeps Astra across sends and reloads until switched, preserving queued requests", () => {
    const session = renderHook(() => useSavedExecutor("chat"));
    const { result } = session;
    act(() => result.current.executor.choose(ASTRA));
    expect(result.current.executor.effort).toBe("xhigh");
    act(() => result.current.executor.tune("high"));
    expect(result.current.executor.effort).toBe("xhigh");
    act(() => result.current.executor.tune("ultra"));
    const workspace = { model: ASTRA, effort: "ultra" };
    const queued = result.current.executor.forTurn(result.current.saved, "first");
    expect(queued?.workspace).toEqual(workspace);
    expect(result.current.executor.forTurn(result.current.saved, "second")).toEqual(queued);
    expect(parseTeam(JSON.stringify(queued))).toEqual(queued);
    session.unmount();

    const reopened = renderHook(() => useSavedExecutor("chat")).result;
    expect(reopened.current.executor.id).toBe(ASTRA);
    expect(reopened.current.executor.forTurn(reopened.current.saved, "third")).toEqual(queued);
    act(() => reopened.current.executor.choose(sol.value));
    expect(reopened.current.executor.forTurn(reopened.current.saved, "fourth")?.workspace).toEqual({ model: sol.value, effort: "medium" });
    expect(queued?.workspace).toEqual(workspace);
    act(() => reopened.current.executor.choose(ASTRA));
    expect(reopened.current.saved.workspace).toEqual({ model: ASTRA, effort: "xhigh" });
    act(() => reopened.current.executor.reset());
    expect(reopened.current.executor.forTurn(reopened.current.saved, "reset")?.workspace).toEqual(routine);
  });

  it("blocks a restored Astra choice while its model or effort is unavailable", () => {
    const workspace = { model: ASTRA, effort: "ultra" };
    rememberTeam("chat", { ...teamDefaults, workspace });
    const { result, rerender } = renderHook((models: typeof gpt) => {
      const { team } = useTeamSettings("chat");
      return useTeamExecutor(models, { google, preferred: team?.workspace });
    }, { initialProps: [sol] });
    expect(result.current.id).toBe(ASTRA);
    expect(() => result.current.forTurn(teamDefaults, "first")).toThrow("unavailable");
    rerender([{ ...astra, supportedEffortLevels: ["xhigh"] }, sol]);
    expect(() => result.current.forTurn(teamDefaults, "retry")).toThrow("no longer offers ultra");
    rerender(gpt);
    expect(result.current.forTurn(teamDefaults, "retry")?.workspace).toEqual(workspace);
  });

  it.each([null, "high"])("requires a valid Astra effort when restoring %s", (effort) => {
    const { result } = renderHook(() => useSavedExecutor("chat"));
    act(() => rememberTeam("chat", { ...teamDefaults, workspace: { model: ASTRA, effort } }));
    expect(result.current.executor.id).toBe(ASTRA);
    expect(() => result.current.executor.forTurn(result.current.saved, "hello")).toThrow("Extra high");
    act(() => result.current.executor.tune("xhigh"));
    expect(result.current.executor.forTurn(result.current.saved, "hello")?.workspace).toEqual({ model: ASTRA, effort: "xhigh" });
  });

  it("offers direct variants and GPT while excluding orchestrators and aliases", () => {
    const alias = { value: "gpt-route", displayName: "Alias", resolvedModel: ASTRA };
    const composite = { value: "gemini-pro-orchestrator-high", displayName: "Orchestrator" };
    const { result } = renderHook(() => useTeamExecutor([...gpt, alias], { google: { ...google, models: [...google.models, composite] } }));
    expect(result.current.models.map((m) => m.value)).toEqual([NEON, claude.value, otherGemini.value, ASTRA, sol.value]);
    act(() => result.current.choose(claude.value));
    act(() => result.current.tune("xhigh"));
    expect(result.current.forTurn(teamDefaults, "continue")?.workspace).toEqual({ model: claude.value, effort: null });
    expect(() => result.current.forTurn(teamDefaults, "", true)).not.toThrow();
    expect(result.current.forTurn(teamDefaults, "check this image", true)?.workspace).toEqual({ model: claude.value, effort: null });
    expect(() => result.current.forTurn(teamDefaults, "   ", false)).toThrow("Add a text request or attach an image first.");
    act(() => result.current.choose(sol.value));
    expect(result.current.effort).toBe("medium");
    act(() => result.current.tune("high"));
    expect(result.current.forTurn(teamDefaults, "check this image", true)?.workspace).toEqual({ model: sol.value, effort: "high" });
    expect(result.current.routedThroughAntigravity).toBe(false);
  });

  it("preserves an explicit choice from Home across session reload and removes it on reset", () => {
    const home = renderHook(() => useSavedExecutor());
    act(() => home.result.current.executor.choose(claude.value));
    expect(home.result.current.executor.defaultSelected).toBe(false);
    act(() => rememberTeam("started-here", home.result.current.saved));
    const session = renderHook(() => useSavedExecutor("started-here"));
    expect(session.result.current.executor.forTurn(session.result.current.saved, "continue")?.workspace).toEqual({ model: claude.value, effort: null });
    act(() => session.result.current.executor.reset());
    session.unmount();
    const reopened = renderHook(() => useSavedExecutor("started-here"));
    expect(reopened.result.current.saved.workspace).toBeUndefined();
    expect(reopened.result.current.executor.forTurn(reopened.result.current.saved, "continue")?.workspace).toEqual(routine);
    expect(home.result.current.saved.workspace?.model).toBe(claude.value);
    act(() => reopened.result.current.executor.choose(NEON));
    expect(reopened.result.current.executor.defaultSelected).toBe(false);
    expect(reopened.result.current.saved.workspace).toEqual(routine);
  });

  it("keeps the solo selection and effort for queued sends, retries and reopening a chat", () => {
    const useSavedSolo = (id: string) => {
      const saved = useSoloModel(id);
      return useTeamExecutor(gpt, {
        google, preferred: saved ?? undefined, save: (choice) => rememberSolo(id, choice ?? null),
      });
    };
    const { result, unmount } = renderHook(() => useSavedSolo("solo"));
    act(() => result.current.choose(ASTRA));
    expect(result.current.effort).toBe("xhigh");
    act(() => result.current.tune("ultra"));
    const queued = result.current.forTurn(directChat(ASTRA), "first");
    expect(queued).toEqual(directChat(ASTRA, "ultra"));
    expect(result.current.forTurn(directChat(ASTRA), "second")).toEqual(queued);
    unmount();
    const { result: reopened } = renderHook(() => useSavedSolo("solo"));
    expect(reopened.current.id).toBe(ASTRA);
    expect(reopened.current.effort).toBe("ultra");
    expect(reopened.current.forTurn(directChat(ASTRA), "retry")).toEqual(queued);
    act(() => reopened.current.choose(NEON));
    expect(reopened.current.id).toBe(NEON);
    expect(queued?.workspace).toEqual({ model: ASTRA, effort: "ultra" });
    act(() => reopened.current.reset());
    expect(reopened.current.defaultSelected).toBe(true);
  });

  it("reads existing solo model ids and keeps Astra separate from native GPT controls", () => {
    localStorage.setItem("exui-solo-model-v1:solo", sol.value);
    const { result } = renderHook(() => useSoloModel("solo"));
    expect(nativeSoloModel(result.current)).toBe(sol.value);
    act(() => rememberSolo("solo", { model: ASTRA, effort: "xhigh" }));
    expect(nativeSoloModel(result.current)).toBeNull();
    act(() => rememberTeam("solo", { ...teamDefaults, workspace: routine }));
    expect(result.current).toEqual({ model: ASTRA, effort: "xhigh" });
    expect(renderHook(() => useSoloModel("other")).result.current).toBeNull();
  });

  it("preserves an unavailable choice until the user explicitly selects another executor", () => {
    const { result, rerender } = renderHook((catalog: TeamCatalog["google"]) => useTeamExecutor(gpt, { google: catalog }), {
      initialProps: { ...google, models: [claude] },
    });
    expect(result.current.id).toBe(NEON);
    expect(() => result.current.forTurn(teamDefaults, "hello")).toThrow("Neon XHigh is unavailable");
    act(() => result.current.choose(claude.value));
    rerender({ ...google, error: "Disconnected" });
    expect(result.current.id).toBe(claude.value);
    expect(result.current.unavailable(claude.value)).toBe(true);
    expect(() => result.current.forTurn(teamDefaults, "hello")).toThrow("Sonnet Low is unavailable");
    act(() => result.current.choose(sol.value));
    expect(result.current.forTurn(teamDefaults, "hello")?.workspace?.model).toBe(sol.value);
    act(() => result.current.reset());
    expect(() => result.current.forTurn(teamDefaults, "hello")).toThrow("Neon XHigh is unavailable");
  });
});
