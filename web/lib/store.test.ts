import { describe, expect, it } from "vitest";
import { emptySession } from "@/lib/session-reducer";
import { forgetSessions, markViewed, sameApartFromStreaming, useSessions } from "@/lib/store";

it("evicts only the confirmed deletions from the transcript cache", () => {
  const kept = emptySession("kept");
  useSessions.setState({ sessions: { kept, moved: emptySession("moved") } });
  forgetSessions(new Set(["moved", "never-opened"]));
  expect(useSessions.getState().sessions).toEqual({ kept });
});

describe("sameApartFromStreaming", () => {
  const base = emptySession("a");
  it("ignores the draft and thinking tokens", () => {
    expect(sameApartFromStreaming(base, { ...base, draft: { messageId: "m", blocks: [] }, thinkingTokens: 42 })).toBe(true);
  });
  it("notices everything else", () => {
    expect(sameApartFromStreaming(base, { ...base, runState: "running" })).toBe(false);
    expect(sameApartFromStreaming(base, { ...base, records: {} })).toBe(false);
  });
});

describe("markViewed", () => {
  it("keeps the session on screen and the most recently viewed ones", () => {
    useSessions.setState({ sessions: {} });
    const ids = Array.from({ length: 12 }, (_, i) => `s${i}`);
    for (const id of ids) {
      useSessions.getState().update(id, (s) => ({ ...s, loaded: true }));
      markViewed(id);
    }
    // Going back to an old one makes it recent again.
    markViewed("s5");
    useSessions.getState().update("s12", (s) => ({ ...s, loaded: true }));
    markViewed("s12");
    const kept = Object.keys(useSessions.getState().sessions).sort();
    expect(kept).toEqual(["s10", "s11", "s12", "s5", "s6", "s7", "s8", "s9", "s4"].sort());
  });
});
