// What the session panel shows, derived from the transcript's display items (lib/conversation.ts):
// the panel and the transcript then agree on what a prompt is and which result belongs to which
// tool call. Everything here is pure, so it is unit-tested without a browser.
//
// Normalized event shapes from the Codex bridge (docs/PROTOCOL.md):
// Edit {file_path, old_string, new_string, replace_all}, Write {file_path, content},
// Agent {description, subagent_type, prompt}, ExitPlanMode {plan, planFilePath}. MultiEdit,
// NotebookEdit and TodoWrite are read as the transcript renders them but no recording proves them.

import type { Item, ToolStatus } from "@/lib/conversation";
import { diffStats, lineCount as lines } from "@/lib/diff-stats";
import type { PendingInput } from "@/lib/types";

type ToolPart = Extract<Extract<Item, { kind: "assistant" }>["parts"][number], { kind: "tool" }>;

export interface ToolCall {
  id: string;
  name: string;
  input: Record<string, unknown>;
  status: ToolStatus;
  /** Text of the tool's result (when it has one). */
  resultText: string;
  /** The user prompt this call answers (its uuid), or null before the first prompt. */
  turn: string | null;
}

export interface Turn {
  uuid: string;
  /** 1-based, in transcript order. */
  number: number;
  text: string;
}

const str = (v: unknown) => (typeof v === "string" ? v : "");

function resultText(p: ToolPart): string {
  const c = p.result?.content;
  if (typeof c === "string") return c;
  if (Array.isArray(c)) return c.map((b) => (b && typeof b === "object" && "text" in b ? String((b as { text: unknown }).text) : "")).join("\n");
  return "";
}

/** Every finished-or-running tool call, in order, with the prompt it belongs to. */
export function toolCalls(items: Item[]): ToolCall[] {
  const out: ToolCall[] = [];
  let turn: string | null = null;
  for (const item of items) {
    if (item.kind === "user") {
      if (!item.pending) turn = item.uuid;
      continue;
    }
    if (item.kind !== "assistant") continue;
    for (const p of item.parts) {
      // A call still streaming its input has no usable input yet.
      if (p.kind !== "tool" || p.inputStreaming !== undefined) continue;
      out.push({ id: p.id, name: p.name, input: p.input, status: p.status, resultText: resultText(p), turn });
    }
  }
  return out;
}

/** The user's prompts, numbered: what "rewind to before this" can point at. */
export function userTurns(items: Item[]): Turn[] {
  const out: Turn[] = [];
  for (const item of items) if (item.kind === "user" && !item.pending) out.push({ uuid: item.uuid, number: out.length + 1, text: item.text });
  return out;
}

// ---------- Changes ----------

export interface ChangeOp {
  callId: string;
  tool: string;
  turn: string | null;
  added: number;
  removed: number;
  /** For the diff view: before and after of this one change. */
  before: string;
  after: string;
}

export interface FileChange {
  path: string;
  added: number;
  removed: number;
  /** Codex wrote the file without having changed it before (new, or replaced whole). */
  written: boolean;
  ops: ChangeOp[];
}

export interface ChangeSummary {
  files: FileChange[];
  added: number;
  removed: number;
  /** Edits that failed (left out of the totals). */
  failed: number;
}

const EDIT_TOOLS = new Set(["Edit", "MultiEdit", "Write", "NotebookEdit"]);

/**
 * Files Codex changed, from the edits it made (not from git: your own uncommitted changes stay
 * out). Only finished edits count; a Write after an earlier Write of the same file is diffed
 * against that earlier content.
 */
export function deriveChanges(calls: ToolCall[]): ChangeSummary {
  const byPath = new Map<string, FileChange>();
  const lastWrite = new Map<string, string>();
  let failed = 0;
  for (const c of calls) {
    if (!EDIT_TOOLS.has(c.name)) continue;
    if (c.status === "error") {
      failed++;
      continue;
    }
    if (c.status !== "done") continue;
    const path = str(c.input.file_path) || str(c.input.notebook_path);
    if (!path) continue;
    const ops: Omit<ChangeOp, "callId" | "tool" | "turn">[] = [];
    if (c.name === "Edit") {
      const before = str(c.input.old_string);
      const after = str(c.input.new_string);
      ops.push({ ...diffStats(before, after), before, after });
    } else if (c.name === "MultiEdit") {
      for (const e of (Array.isArray(c.input.edits) ? c.input.edits : []) as { old_string?: unknown; new_string?: unknown }[]) {
        const before = str(e.old_string);
        const after = str(e.new_string);
        ops.push({ ...diffStats(before, after), before, after });
      }
    } else if (c.name === "Write") {
      const after = str(c.input.content);
      const before = lastWrite.get(path);
      ops.push(before === undefined ? { added: lines(after), removed: 0, before: "", after } : { ...diffStats(before, after), before, after });
      lastWrite.set(path, after);
    } else {
      const after = str(c.input.new_source);
      ops.push({ added: lines(after), removed: 0, before: "", after });
    }
    let f = byPath.get(path);
    if (!f) {
      f = { path, added: 0, removed: 0, written: c.name === "Write", ops: [] };
      byPath.set(path, f);
    }
    for (const op of ops) {
      f.ops.push({ ...op, callId: c.id, tool: c.name, turn: c.turn });
      f.added += op.added;
      f.removed += op.removed;
    }
  }
  const files = [...byPath.values()];
  return {
    files,
    added: files.reduce((n, f) => n + f.added, 0),
    removed: files.reduce((n, f) => n + f.removed, 0),
    failed,
  };
}

// ---------- Todos ----------

export interface Todo {
  content: string;
  status: "pending" | "in_progress" | "completed";
  activeForm?: string;
}

/** Tools that carry Codex's todo list. The driver normalizes plan updates as TodoWrite. */
const TODO_TOOLS = new Set(["TodoWrite"]);

export function latestTodos(calls: ToolCall[]): { todos: Todo[]; done: number; callId: string } | null {
  for (let i = calls.length - 1; i >= 0; i--) {
    const c = calls[i]!;
    if (!TODO_TOOLS.has(c.name) || c.status === "error" || !Array.isArray(c.input.todos)) continue;
    const todos = (c.input.todos as Partial<Todo>[])
      .filter((t) => typeof t?.content === "string")
      .map((t) => ({
        content: t.content!,
        status: t.status === "in_progress" || t.status === "completed" ? t.status : "pending",
        ...(typeof t.activeForm === "string" ? { activeForm: t.activeForm } : {}),
      })) satisfies Todo[];
    return { todos, done: todos.filter((t) => t.status === "completed").length, callId: c.id };
  }
  return null;
}

// ---------- Plans ----------

export type PlanStatus = "awaiting" | "approved" | "rejected" | "stopped";

export interface PlanEntry {
  callId: string;
  plan: string;
  planFilePath: string | null;
  status: PlanStatus;
  /** What the user said when they sent the plan back. */
  feedback: string | null;
}

/** Every plan Codex proposed, newest first. */
export function plans(calls: ToolCall[], pending: PendingInput[]): PlanEntry[] {
  const out: PlanEntry[] = [];
  for (const c of calls) {
    if (c.name !== "ExitPlanMode") continue;
    const awaiting = pending.some((p) => p.kind === "plan" && p.toolUseId === c.id);
    const status: PlanStatus = awaiting ? "awaiting" : c.status === "done" ? "approved" : c.status === "error" ? "rejected" : c.status === "running" ? "awaiting" : "stopped";
    out.push({
      callId: c.id,
      plan: str(c.input.plan),
      planFilePath: str(c.input.planFilePath) || null,
      status,
      feedback: status === "rejected" ? c.resultText || null : null,
    });
  }
  return out.reverse();
}

// ---------- Subagents ----------

export interface SubagentTask {
  callId: string;
  description: string;
  agentType: string;
  prompt: string;
  status: ToolStatus;
  /** Messages the subagent sent while you watched (not kept in the transcript). */
  steps: number;
  result: string;
}

/** Subagent calls (`Agent`; `Task` in older versions). */
export function subagentTasks(calls: ToolCall[], steps: Record<string, number>): SubagentTask[] {
  return calls
    .filter((c) => c.name === "Agent" || c.name === "Task")
    .map((c) => ({
      callId: c.id,
      description: str(c.input.description) || "Subagent",
      agentType: str(c.input.subagent_type) || "general-purpose",
      prompt: str(c.input.prompt),
      status: c.status,
      steps: steps[c.id] ?? 0,
      result: c.resultText,
    }));
}

// ---------- Context ----------

export interface ContextCategory {
  id: string;
  name: string;
  tokens: number;
  kind: "used" | "deferred" | "buffer" | "free";
}

export interface ContextUsage {
  categories: ContextCategory[];
  totalTokens: number;
  maxTokens: number;
  /** Tokens at which Codex compacts the conversation (absent when auto-compact is off). */
  compactAt: number | null;
  model: string | null;
}

const KINDS = new Set(["used", "deferred", "buffer", "free"]);
const num = (v: unknown) => (typeof v === "number" && Number.isFinite(v) && v >= 0 ? v : null);

/** A `get_context_usage` reply, checked; null when it isn't one. */
export function parseContextUsage(raw: unknown): ContextUsage | null {
  if (!raw || typeof raw !== "object") return null;
  const r = raw as Record<string, unknown>;
  const maxTokens = num(r.maxTokens);
  if (!maxTokens || !Array.isArray(r.categories)) return null;
  const categories = (r.categories as Record<string, unknown>[])
    .filter((c) => c && typeof c.name === "string" && num(c.tokens) !== null)
    .map((c) => ({
      id: str(c.id) || str(c.name),
      name: str(c.name),
      tokens: num(c.tokens)!,
      kind: (KINDS.has(str(c.kind)) ? str(c.kind) : c.isDeferred ? "deferred" : "used") as ContextCategory["kind"],
    }));
  const used = categories.filter((c) => c.kind === "used").reduce((n, c) => n + c.tokens, 0);
  return {
    categories,
    totalTokens: num(r.totalTokens) ?? used,
    maxTokens,
    compactAt: r.isAutoCompactEnabled === false ? null : num(r.autoCompactThreshold),
    model: str(r.model) || null,
  };
}

// ---------- Rewind ----------

export interface RewindPreview {
  canRewind: boolean;
  previewToken?: string;
  files: string[];
  /** Lines the rewind removes (what Codex added) and puts back (what Codex removed). */
  linesRemoved: number;
  linesRestored: number;
  error: string | null;
}

/**
 * A `rewind_files` dry run. Its counts describe the undo: `deletions` are lines the rewind takes
 * out (ones Codex added), `insertions` lines it puts back.
 */
export function parseRewindPreview(raw: unknown): RewindPreview {
  const r = (raw && typeof raw === "object" ? raw : {}) as Record<string, unknown>;
  return {
    canRewind: r.canRewind === true,
    previewToken: str(r.previewToken) || undefined,
    files: Array.isArray(r.filesChanged) ? r.filesChanged.filter((f): f is string => typeof f === "string") : [],
    linesRemoved: num(r.deletions) ?? 0,
    linesRestored: num(r.insertions) ?? 0,
    error: str(r.error) || null,
  };
}

export interface PanelTabState {
  id: string;
  /** Something happened there (an empty Changes list, or bare context numbers, don't count). */
  hasContent: boolean;
  /** Something there waits for you (a proposed plan). */
  urgent?: boolean;
}

/**
 * Which session panel tab to show, given the one showing now (`shown`) and whether you picked it:
 * - a tab you picked stays;
 * - otherwise one that waits for you comes forward;
 * - otherwise the tab showing stays while it has something (no jumping away mid-read);
 * - otherwise your usual tab if it has something, else the first that does, else your usual tab.
 */
export function panelTab(tabs: PanelTabState[], shown: string | null, picked: boolean, usual: string | null): string {
  const find = (id: string | null) => (id ? tabs.find((t) => t.id === id) : undefined);
  const current = find(shown);
  if (current && picked) return current.id;
  const urgent = tabs.find((t) => t.urgent);
  if (urgent) return urgent.id;
  if (current?.hasContent) return current.id;
  if (find(usual)?.hasContent) return usual!;
  return tabs.find((t) => t.hasContent)?.id ?? find(usual)?.id ?? tabs[0]?.id ?? "changes";
}
