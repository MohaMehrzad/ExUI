// @vitest-environment node
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { buildItems, type Item } from "@/lib/conversation";
import { applyCli, emptySession, type SessionState } from "@/lib/session-reducer";
import {
  deriveChanges,
  latestTodos,
  parseContextUsage,
  panelTab,
  parseRewindPreview,
  plans,
  subagentTasks,
  toolCalls,
  userTurns,
  type PanelTabState,
  type ToolCall,
} from "@/lib/session-insights";
import type { PendingInput } from "@/lib/types";

// ---------- recorded legacy protocol traffic, replayed through the app's own reducer ----------

type Line = { dir: string; payload: unknown };
const fixture = (name: string): Line[] =>
  readFileSync(fileURLToPath(new URL(`../../fixtures/protocol/2.1.337/${name}.jsonl`, import.meta.url)), "utf8")
    .split("\n")
    .filter(Boolean)
    .map((l) => JSON.parse(l) as Line);

function replay(name: string): { state: SessionState; items: Item[]; lines: Line[] } {
  const lines = fixture(name);
  let state = emptySession("fixture");
  for (const l of lines) {
    const p = l.payload as { type?: string } | null;
    if (l.dir === "out" && p && typeof p === "object" && ["user", "assistant", "system", "result", "stream_event"].includes(p.type ?? "")) {
      state = applyCli(state, p as never);
    }
  }
  return { state, items: buildItems(state.records, state.order, state.draft, false), lines };
}

const reply = (lines: Line[], has: string) =>
  lines.map((l) => l.payload as { type?: string; response?: { response?: Record<string, unknown> } }).find((p) => p?.type === "control_response" && p.response?.response && has in p.response.response)!.response!
    .response;

describe("replaying todos_tasks (legacy wire format 2.1.337)", () => {
  const { state, items, lines } = replay("todos_tasks");
  const calls = toolCalls(items);
  const note = lines.find((l) => l.dir === "note" && typeof l.payload === "object" && l.payload && "first" in l.payload)!.payload as { first: string; second: string };

  it("finds both prompts, in order", () => {
    expect(userTurns(items).map((t) => [t.number, t.uuid])).toEqual([
      [1, note.first],
      [2, note.second],
    ]);
  });

  it("lists the files Codex changed, each change under the prompt that caused it", () => {
    const c = deriveChanges(calls);
    const byName: Record<string, (typeof c.files)[number]> = Object.fromEntries(c.files.map((f) => [f.path.split("/").pop() ?? f.path, f]));
    expect(Object.keys(byName).sort()).toEqual(["app.txt", "count.txt"]);
    expect(byName["app.txt"]!.ops.map((o) => [o.tool, o.turn])).toEqual([
      ["Edit", note.first],
      ["Edit", note.first],
    ]);
    expect(byName["count.txt"]).toMatchObject({ added: 1, removed: 0, written: true });
    expect(byName["count.txt"]!.ops[0]!.turn).toBe(note.second);
    expect(c.failed).toBe(0);
  });

  it("shows the subagent with the steps it took", () => {
    // Its Read call, the Read result and its final answer: three messages under the Agent call.
    expect(subagentTasks(calls, state.subagentSteps)).toEqual([
      expect.objectContaining({ description: "Count lines", agentType: "general-purpose", status: "done", steps: 3 }),
    ]);
  });

  it("has no todo list (this CLI offers no todo tool in SDK mode)", () => {
    expect(latestTodos(calls)).toBeNull();
  });

  it("retains the native file preview token for confirmation", () => {
    expect(parseRewindPreview({ canRewind: true, previewToken: "state" }).previewToken).toBe("state");
    expect(parseRewindPreview({ canRewind: true, previewToken: 0 }).previewToken).toBeUndefined();
  });

  it("reads the recorded rewind dry run as an undo", () => {
    const preview = parseRewindPreview(reply(lines, "canRewind"));
    expect(preview).toMatchObject({ canRewind: true, linesRemoved: 3, linesRestored: 1 });
    expect(preview.files.map((f) => f.split("/").pop())).toEqual(["app.txt", "count.txt"]);
  });

  it("reads the recorded mid-turn context usage", () => {
    const u = parseContextUsage(reply(lines, "categories"))!;
    expect(u.maxTokens).toBeGreaterThan(0);
    expect(u.totalTokens).toBe(u.categories.filter((c) => c.kind === "used").reduce((n, c) => n + c.tokens, 0));
  });
});

describe("replaying plan_mode (legacy wire format 2.1.337)", () => {
  it("finds the approved plan and where it was saved", () => {
    const { items } = replay("plan_mode");
    const [plan, ...rest] = plans(toolCalls(items), []);
    expect(rest).toEqual([]);
    expect(plan).toMatchObject({ status: "approved", feedback: null });
    expect(plan!.plan.length).toBeGreaterThan(0);
    expect(plan!.planFilePath).toMatch(/\.claude\/plans\/.+\.md$/);
  });
});

// ---------- rules that recordings don't cover ----------

const call = (over: Partial<ToolCall> & Pick<ToolCall, "name" | "input">): ToolCall => ({ id: Math.random().toString(36).slice(2), status: "done", resultText: "", turn: "t1", ...over });

describe("deriveChanges", () => {
  it("diffs a second Write of a file against the first, and counts failed edits apart", () => {
    const c = deriveChanges([
      call({ name: "Write", input: { file_path: "/p/a.txt", content: "one\ntwo\n" } }),
      call({ name: "Write", input: { file_path: "/p/a.txt", content: "one\nthree\n" } }),
      call({ name: "Edit", status: "error", input: { file_path: "/p/a.txt", old_string: "x", new_string: "y" } }),
      call({ name: "Edit", status: "running", input: { file_path: "/p/b.txt", old_string: "x", new_string: "y" } }),
    ]);
    expect(c.files).toHaveLength(1);
    expect(c.files[0]).toMatchObject({ path: "/p/a.txt", added: 3, removed: 1 });
    expect(c.failed).toBe(1);
  });

  it("adds up every edit of a MultiEdit", () => {
    const c = deriveChanges([call({ name: "MultiEdit", input: { file_path: "/p/a.txt", edits: [{ old_string: "a", new_string: "b" }, { old_string: "c", new_string: "d\ne" }] } })]);
    expect(c.files[0]).toMatchObject({ added: 3, removed: 2 });
    expect(c.files[0]!.ops).toHaveLength(2);
  });
});

describe("latestTodos", () => {
  it("takes the newest list and counts what is done", () => {
    const t = latestTodos([
      call({ name: "TodoWrite", input: { todos: [{ content: "a", status: "pending" }] } }),
      call({ name: "TodoWrite", input: { todos: [{ content: "a", status: "completed" }, { content: "b", status: "in_progress", activeForm: "Doing b" }, { content: "c", status: "weird" }] } }),
    ])!;
    expect(t.done).toBe(1);
    expect(t.todos.map((x) => x.status)).toEqual(["completed", "in_progress", "pending"]);
  });
});

describe("plans", () => {
  it("knows which plan is waiting for you and which you sent back", () => {
    const waiting = call({ id: "p2", name: "ExitPlanMode", status: "running", input: { plan: "Second" } });
    const list = plans([call({ id: "p1", name: "ExitPlanMode", status: "error", resultText: "Use a smaller change", input: { plan: "First" } }), waiting], [
      { kind: "plan", toolUseId: "p2" } as PendingInput,
    ]);
    expect(list.map((p) => [p.plan, p.status, p.feedback])).toEqual([
      ["Second", "awaiting", null],
      ["First", "rejected", "Use a smaller change"],
    ]);
  });
});

describe("parseContextUsage", () => {
  it("refuses replies that aren't context usage", () => {
    expect(parseContextUsage(null)).toBeNull();
    expect(parseContextUsage({ categories: [] })).toBeNull();
  });
  it("leaves out the compact line when auto-compact is off", () => {
    expect(parseContextUsage({ maxTokens: 100, categories: [], autoCompactThreshold: 90, isAutoCompactEnabled: false })!.compactAt).toBeNull();
  });
});

describe("panelTab", () => {
  const tabs = (over: Partial<Record<string, Partial<PanelTabState>>> = {}): PanelTabState[] =>
    ["changes", "context", "plan", "tasks", "todos"].map((id) => ({ id, hasContent: false, ...over[id] }));

  it("opens on the tab with something in it, not an empty Changes", () => {
    expect(panelTab(tabs({ todos: { hasContent: true } }), "changes", false, null)).toBe("todos");
  });
  it("keeps your usual tab when it has something", () => {
    expect(panelTab(tabs({ changes: { hasContent: true }, tasks: { hasContent: true } }), null, false, "tasks")).toBe("tasks");
  });
  it("skips your usual tab while it's empty here", () => {
    expect(panelTab(tabs({ changes: { hasContent: true } }), null, false, "tasks")).toBe("changes");
  });
  it("brings a plan that waits for you forward, and stays on it once approved", () => {
    const waiting = tabs({ changes: { hasContent: true }, plan: { hasContent: true, urgent: true } });
    expect(panelTab(waiting, "changes", false, "changes")).toBe("plan");
    const approved = tabs({ changes: { hasContent: true }, plan: { hasContent: true } });
    expect(panelTab(approved, "plan", false, "changes")).toBe("plan");
  });
  it("a tab you picked stays, even an empty one", () => {
    expect(panelTab(tabs({ plan: { hasContent: true, urgent: true } }), "changes", true, null)).toBe("changes");
  });
  it("falls back to your usual tab, then the first one", () => {
    expect(panelTab(tabs(), null, false, "context")).toBe("context");
    expect(panelTab(tabs(), null, false, null)).toBe("changes");
    expect(panelTab(tabs(), null, false, "gone")).toBe("changes");
  });
});
