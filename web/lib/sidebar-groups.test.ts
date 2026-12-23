import { describe, expect, it } from "vitest";
import { groupSessions, numberedSessions } from "@/lib/sidebar-groups";
import type { LiveStatus, SessionItem } from "@/lib/types";

const item = (sessionId: string, cwd: string, updatedAt: string, extra: Partial<SessionItem> = {}): SessionItem => ({
  pinned: false,
  archived: false,
  live: null,
  external: false,
  sessionId,
  cwd,
  title: sessionId,
  titleSource: "prompt",
  firstPrompt: null,
  createdAt: updatedAt,
  updatedAt,
  gitBranch: null,
  version: null,
  entrypoint: null,
  leafUuid: null,
  messageCount: 1,
  costUsd: null,
  model: null,
  forkedFrom: null,
  size: 0,
  ...extra,
});

const live = (sessionId: string, state: LiveStatus["state"]): LiveStatus => ({ sessionId, cwd: "/p", state, title: null, pending: 0, kind: "chat" });

describe("groupSessions", () => {
  const list = [item("a", "/p/app", "2026-12-08T10:00:00Z"), item("b", "/p/app", "2026-12-08T09:00:00Z"), item("c", "/p/web", "2026-12-08T08:00:00Z")];

  it("lists a busy session once, under Active, and not again in its folder", () => {
    const { active, groups } = groupSessions(list, [], { a: live("a", "running") });
    expect(active.map((s) => s.sessionId)).toEqual(["a"]);
    expect(groups.flatMap((g) => g.sessions.map((s) => s.sessionId))).toEqual(["b", "c"]);
  });

  it("keeps the folder order while its newest session is busy", () => {
    const { groups } = groupSessions(list, [], { a: live("a", "awaiting_input") });
    expect(groups.map((g) => g.cwd)).toEqual(["/p/app", "/p/web"]);
  });

  it("drops a folder whose only session is listed under Active", () => {
    const { groups } = groupSessions(list, [], { c: live("c", "running") });
    expect(groups.map((g) => g.cwd)).toEqual(["/p/app"]);
  });

  it("idle and exited sessions stay in their folder", () => {
    const { active, groups } = groupSessions(list, [], { a: live("a", "idle"), b: live("b", "exited") });
    expect(active).toEqual([]);
    expect(groups[0]!.sessions.map((s) => s.sessionId)).toEqual(["a", "b"]);
  });

  it("numbers each row once, in the order shown", () => {
    const { active, groups } = groupSessions(list, [], { b: live("b", "running") });
    expect(numberedSessions(active, groups).map((s) => s.sessionId)).toEqual(["b", "a", "c"]);
  });
});

describe("Active order", () => {
  it("puts sessions waiting for you before the ones that are just working", () => {
    const list = [item("a", "/p", "2026-12-08T10:00:00Z"), item("b", "/p", "2026-12-08T09:00:00Z"), item("c", "/p", "2026-12-08T08:00:00Z")];
    const { active } = groupSessions(list, [], { a: live("a", "running"), b: live("b", "awaiting_input"), c: live("c", "running") });
    expect(active.map((s) => s.sessionId)).toEqual(["b", "a", "c"]);
  });
});
