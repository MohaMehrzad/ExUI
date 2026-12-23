import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ASTRA, NEON, parseTeam, rememberTeam, switchTeamLead, teamDefaults, teamForTurn, useTeamSettings } from "@/lib/agent-team";
import { buildItems } from "@/lib/conversation";
import { departments, roleAt, teamRole } from "@/lib/team-roles";
import { addOptimistic, applyCli, applyEvent, applySnapshot, applyTeamRating, emptySession, mergePage } from "@/lib/session-reducer";
import type { ChatRecord, SessionSnapshot, TeamRun, TranscriptPage } from "@/lib/types";

function run(fields: Partial<TeamRun> = {}): TeamRun {
  return {
    revision: 0, clientUuid: "request-1", options: { ...teamDefaults, lead: "astra" }, phase: "complete", executor: ASTRA,
    prompt: "compare the proposals", plan: "independent review", sharedFiles: [], warnings: [],
    agents: [{ model: NEON, role: "review", task: "compare", reason: "reasoning", state: "done",
      output: "evidence", elapsedMs: 321, used: true, helpful: null }],
    answer: "lead synthesis", handoff: "lead synthesis", turnId: "turn", messageId: "answer",
    startedAt: 1, finishedAt: 2, ...fields,
  };
}
const native: ChatRecord = {
  uuid: "answer", turnId: "turn", type: "assistant",
  message: { role: "assistant", content: [{ type: "text", text: "workspace" }] },
};
const page = (...records: ChatRecord[]): TranscriptPage => ({
  records, hasMore: false, cursor: null, leafUuid: null, total: records.length,
});
const planning = run({ phase: "planning", agents: [], finishedAt: null, turnId: null, messageId: null, answer: "", handoff: "" });
const snapshot: SessionSnapshot = {
  sessionId: "s", cwd: "/example", state: "running", permissionMode: null, model: ASTRA, title: null, pending: [],
  queue: [], team: planning, inflight: [], init: null, capabilities: null, cliVersion: null, lastResult: null, lastSeq: 1,
  startedAt: 1, turnStartedAt: 1, exit: null,
};

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  localStorage.clear();
});

describe("team selection", () => {
  it("promotes a pinned specialist, retaining team size, order and file preferences", () => {
    const initial = { ...teamDefaults, lead: "astra" as const, workers: ["gemini-helium-high", NEON, "gpt-6.2-sol"], shareMentions: true };
    const changed = switchTeamLead(initial, "neon");
    expect(changed).toEqual({ ...initial, lead: "neon", workers: ["gemini-helium-high", ASTRA, "gpt-6.2-sol"] });
    expect(switchTeamLead(changed, "astra")).toEqual(initial);
    expect(switchTeamLead(teamDefaults, "neon")).toEqual({ ...teamDefaults, lead: "neon" });
    expect(switchTeamLead(initial, "astra")).toBe(initial);
  });

  it("keeps the lead out of its roster and rejects corrupt stored options", () => {
    expect(parseTeam(null)).toBeNull();
    expect(parseTeam("{")).toBeNull();
    for (const fields of [
      { lead: "unknown" }, { limit: 7 }, { limit: 0 }, { limit: 1.5 }, { shareMentions: 1 },
      { workers: [null] }, { workers: [NEON, NEON] }, { workers: ["gpt-"] }, { workers: ["gemini-test --flag"] },
      { workers: ["claude-test"] }, { workers: ["claude-opus-"] }, { workers: ["claude-sonnet-5-5-low --flag"] },
      { lead: "astra", workers: [ASTRA] }, { lead: "neon", workers: [NEON] }, { limit: 1, workers: ["gpt-other", NEON] },
      { roleIds: ["R0000"] }, { roleIds: ["R1001"] }, { roleIds: ["R0001", "R0001"] }, { roleIds: ["R0001"], workers: [ASTRA] },
      { roleIds: ["R0001", "R0002"], limit: 1 }, { fallback: true, lead: "astra" }, { fallback: true, workers: [ASTRA] },
      { efforts: { [ASTRA]: "high" } }, { workers: [ASTRA], efforts: { [ASTRA]: "--high" } }, { shareChanges: 1 },
      { maxCalls: 7 }, { maxCalls: 33 }, { maxCalls: 8.5 },
    ]) {
      expect(parseTeam(JSON.stringify({ ...teamDefaults, ...fields }))).toBeNull();
    }
    const valid = { ...teamDefaults, lead: "neon", workers: [ASTRA] };
    expect(parseTeam(JSON.stringify({ ...valid, privatePrompt: "discard" }))).toEqual(valid);
  });

  it("round-trips previous and current settings without enabling extra data flows", () => {
    const legacy = { lead: "astra", limit: 3, workers: [NEON], shareMentions: true };
    const pinned = { ...teamDefaults, workers: [ASTRA], efforts: { [ASTRA]: "high" } };
    for (const choice of [legacy, pinned, { ...teamDefaults, roleIds: ["R0004", "R1000"], maxCalls: 8, shareChanges: true, fallback: true }]) {
      expect(parseTeam(JSON.stringify(choice))).toEqual(choice);
    }
    expect(switchTeamLead(pinned, "astra")).toEqual({ ...teamDefaults, lead: "astra", workers: [NEON] });
    const preset = { ...teamDefaults, workers: ["gemini-pro-orchestrator-high"] };
    expect(() => teamForTurn(parseTeam(JSON.stringify(preset)), "run")).toThrow("replace");
  });

  it("maps all 1,000 stable role IDs to distinct jobs across ten departments", () => {
    const jobs = Array.from({ length: 1000 }, (_, i) => roleAt(i));
    expect(jobs.map((job) => teamRole(job.id))).toEqual(jobs);
    expect(new Set(jobs.map(({ department, title, subject }) => [department, title, subject].join("/"))).size).toBe(1000);
    for (const d of departments) expect(jobs.slice(0, 100).filter((job) => job.department === d)).toHaveLength(10);
    expect(teamRole("R0001")).toMatchObject({ title: "Analyst", department: "Architecture", subject: "Requirements" });
    expect(teamRole("R1000")).toMatchObject({ title: "Verifier", department: "Reliability", subject: "Failure recovery" });
  });

  it("preserves all six Antigravity Claude variants across reload and lead changes", () => {
    const workers = ["opus", "sonnet"].flatMap((family) =>
      ["low", "medium", "high"].map((level) => `claude-${family}-5-5-${level}`));
    const pinned = { ...teamDefaults, limit: 6, workers };
    expect(parseTeam(JSON.stringify(pinned))).toEqual(pinned);
    const changed = switchTeamLead(pinned, "neon");
    expect(changed).toEqual({ ...pinned, lead: "neon" });
    rememberTeam("with-claude", changed);
    const { result } = renderHook(() => useTeamSettings("with-claude"));
    expect(result.current.team).toEqual(changed);
  });

  it("isolates saved settings by session and allows an explicit return to solo", () => {
    const { result } = renderHook(() => [useTeamSettings("s"), useTeamSettings("other")] as const);
    expect(result.current[0].team).toBeNull();
    act(() => result.current[0].selectTeam(teamDefaults));
    expect(result.current[0].team).toEqual(teamDefaults);
    expect(result.current[1].team).toBeNull();
    act(() => rememberTeam("s", null));
    expect(result.current[0].team).toBeNull();
  });

  it("keeps explicit choices in the current tab when storage is blocked", () => {
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => { throw new Error("blocked"); });
    vi.spyOn(Storage.prototype, "removeItem").mockImplementation(() => { throw new Error("blocked"); });
    const { result } = renderHook(() => useTeamSettings("private"));
    act(() => result.current.selectTeam(teamDefaults));
    expect(result.current.team).toEqual(teamDefaults);
    act(() => result.current.selectTeam(null));
    expect(result.current.team).toBeNull();
  });

  it("preserves workspace commands, ordinary chat and image-only rules", () => {
    expect(teamForTurn(null, "")).toBeUndefined();
    for (const command of [" /compact", "/review branch", "/compact\nnotes"]) {
      expect(teamForTurn(teamDefaults, command)).toBeUndefined();
    }
    expect(teamForTurn(teamDefaults, "/reviewer")).toEqual(teamDefaults);
    expect(() => teamForTurn(teamDefaults, " ")).toThrow("Add a text request or attach an image");
    expect(teamForTurn(teamDefaults, "", true)).toEqual(teamDefaults);
  });
});

describe("team transcript", () => {
  it.each(["failed", "stopped"] as const)("replays planning once and removes only its pending message when %s", (phase) => {
    const start = addOptimistic(emptySession("s"), "other", planning.prompt, []);
    let s = applySnapshot(start, snapshot);
    s = applyEvent(s, { type: "team", run: planning });
    expect(s.order).toEqual(["other", "request-1"]);
    s = applyEvent(s, { type: "team", run: { ...planning, phase, finishedAt: 2 } });
    expect(s.order).toEqual(["other"]);
    expect(addOptimistic(s, planning.clientUuid, planning.prompt, [])).toBe(s);
    expect(s.team?.prompt).toBe(planning.prompt);
  });

  it("keeps the confirmed user message when the native ID arrives", () => {
    const s = applySnapshot(emptySession("s"), snapshot);
    const confirmed = applyCli(s, { type: "user", uuid: "turn", turnId: "turn", clientUuid: planning.clientUuid,
      message: { role: "user", content: planning.prompt } });
    expect(applyEvent(confirmed, { type: "team", run: run() }).order).toEqual(["turn"]);
  });

  it("preserves the latest rating across stale pages, repeated native echoes and unrelated votes", () => {
    const initial = run();
    const voted = run({ revision: 2, agents: [{ ...initial.agents[0]!, helpful: false }] });
    const first = mergePage(emptySession("s"), page({ ...native, team: initial }), false);
    let s = applyTeamRating(first, voted);
    expect(s.records.answer?.team?.agents[0]?.helpful).toBe(false);
    expect(applyTeamRating(s, { ...initial, revision: 1 })).toBe(s);
    expect(applyTeamRating(s, { ...initial, revision: 3, turnId: "another" })).toBe(s);
    s = applyCli(s, native);
    s = mergePage(s, page({ ...native, team: initial }), false);
    s = mergePage(s, page(native), true);
    expect(s.order).toEqual(["answer"]);
    expect(s.records.answer?.team).toEqual(voted);
    expect(buildItems(s.records, s.order, null, false)).toMatchObject([
      { kind: "assistant", parts: [{ text: "lead synthesis", original: "workspace", team: voted }] },
    ]);
    expect(mergePage(s, page({ ...native, turnId: "replaced" }), false).records.answer?.team).toBeUndefined();
  });

  it("retains the original answer if the review fails or endorses it unchanged", () => {
    for (const phase of ["complete", "partial"] as const) {
      const team = run({ answer: "", phase });
      const s = mergePage(emptySession("s"), page({ ...native, team }), false);
      expect(buildItems(s.records, s.order, null, false)).toMatchObject([
        { kind: "assistant", parts: [{ text: "workspace", original: "workspace", team }] },
      ]);
    }
  });
});
