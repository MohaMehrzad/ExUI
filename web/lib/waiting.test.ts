import { describe, expect, it } from "vitest";
import { nextWaiting, waitingSessions } from "@/lib/waiting";
import type { LiveStatus } from "@/lib/types";

const live = (sessionId: string, state: LiveStatus["state"]): LiveStatus => ({ sessionId, cwd: "/p", state, title: sessionId, pending: 1, kind: "chat" });

describe("waiting sessions", () => {
  const all = { b: live("b", "awaiting_input"), a: live("a", "awaiting_input"), c: live("c", "running"), d: live("d", "awaiting_input") };
  const waiting = waitingSessions(all);

  it("lists only sessions waiting for input, in a stable order", () => {
    expect(waiting.map((w) => w.sessionId)).toEqual(["a", "b", "d"]);
  });
  it("goes to the next one after the session on screen, wrapping around", () => {
    expect(nextWaiting(waiting, "a")?.sessionId).toBe("b");
    expect(nextWaiting(waiting, "d")?.sessionId).toBe("a");
  });
  it("from anywhere else, starts with the first", () => {
    expect(nextWaiting(waiting, null)?.sessionId).toBe("a");
    expect(nextWaiting(waiting, "c")?.sessionId).toBe("a");
  });
  it("has nowhere to go when only the session on screen waits", () => {
    expect(nextWaiting([live("a", "awaiting_input")], "a")).toBeNull();
    expect(nextWaiting([], null)).toBeNull();
  });
});
