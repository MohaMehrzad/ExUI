import { describe, expect, it } from "vitest";
import { emptySession } from "@/lib/session-reducer";
import { signalFor } from "@/lib/signal";
import type { PendingInput } from "@/lib/types";

const base = emptySession("s");

describe("signalFor", () => {
  it("is quiet while a session just waits", () => {
    expect(signalFor({ ...base, runState: "idle" })).toBeNull();
    expect(signalFor({ ...base, runState: "offline" })).toBeNull();
  });
  it("shows Codex working", () => {
    expect(signalFor({ ...base, runState: "running" })).toBe("working");
    expect(signalFor({ ...base, runState: "starting" })).toBe("working");
  });
  it("puts anything waiting for you first", () => {
    expect(signalFor({ ...base, runState: "awaiting_input" })).toBe("needs-you");
    expect(signalFor({ ...base, runState: "running", pending: [{ kind: "permission" } as PendingInput] })).toBe("needs-you");
  });
  it("marks a crash, but not a normal stop", () => {
    expect(signalFor({ ...base, runState: "offline", exit: { code: 3, expected: false, stderrTail: "" } as never })).toBe("error");
    expect(signalFor({ ...base, runState: "offline", exit: { code: 0, expected: true, stderrTail: "" } as never })).toBeNull();
  });
});
