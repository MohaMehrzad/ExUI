// The one lit signal in the UI (design principle 2): a thin line along the top of the conversation
// in the colour of what the session needs from you. Nothing shows while it simply waits.

import type { SessionState } from "@/lib/session-reducer";

export type Signal = "working" | "needs-you" | "error" | null;

export function signalFor(s: Pick<SessionState, "runState" | "exit" | "pending">): Signal {
  // A question, a permission or a plan waiting for you outranks everything else.
  if (s.runState === "awaiting_input" || s.pending.length > 0) return "needs-you";
  if (s.runState === "running" || s.runState === "starting") return "working";
  if (s.exit && !s.exit.expected) return "error";
  return null;
}
