// Turns records + the streaming draft into display items: user prompts, assistant turns (text,
// thinking and tool calls paired with their results), dividers and notices.

import type { ChatRecord, ContentBlock, ImageBlock, PendingInput, ToolResultBlock, ToolUseBlock } from "@/lib/types";
import type { Draft } from "@/lib/session-reducer";

export type ToolStatus = "running" | "done" | "error" | "stopped";

export type Part =
  | { kind: "text"; key: string; text: string; streaming: boolean; team?: ChatRecord["team"]; original?: string }
  | { kind: "thinking"; key: string; text: string; streaming: boolean }
  | {
      kind: "tool";
      key: string;
      id: string;
      name: string;
      input: Record<string, unknown>;
      inputStreaming?: string;
      result: ToolResultBlock | null;
      status: ToolStatus;
      /** A todo list a later TodoWrite replaced (shown folded; the latest stays open). */
      superseded?: boolean;
    };

export type Item =
  | { kind: "user"; key: string; uuid: string; text: string; images: ImageBlock[]; pending: boolean; command: string | null }
  | { kind: "assistant"; key: string; parts: Part[]; model: string | null; streaming: boolean }
  | { kind: "divider"; key: string; label: string }
  | { kind: "notice"; key: string; tone: "muted" | "error"; text: string; pre?: boolean };

const INTERRUPTED = "[Request interrupted by user";

function textOf(content: string | ContentBlock[] | undefined): string {
  if (typeof content === "string") return content;
  if (!content) return "";
  return content
    .filter((b): b is { type: "text"; text: string } => b.type === "text")
    .map((b) => b.text)
    .join("\n");
}

function tag(text: string, name: string): string | null {
  const m = text.match(new RegExp(`<${name}>([\\s\\S]*?)</${name}>`));
  return m ? m[1]!.trim() : null;
}

/** Slash command invocations are stored as `<command-name>/x</command-name><command-args>…`. */
function parseCommand(text: string): string | null {
  let rest = text.trim();
  let named = false;
  while (rest) {
    const tag = /^<command-(name|message|args)>/.exec(rest);
    if (!tag) return null;
    const end = "</command-" + tag[1] + ">";
    const offset = rest.indexOf(end);
    if (offset < 0 || (tag[1] === "name" && named)) return null;
    if (tag[1] === "name") named = true;
    rest = rest.slice(offset + end.length).trimStart();
  }
  const name = tag(text, "command-name");
  if (!name) return null;
  const args = tag(text, "command-args") ?? "";
  return `${name.startsWith("/") ? name : `/${name}`}${args ? ` ${args}` : ""}`;
}

const messageItemKey = (msgId: string) => `msg:${msgId}`;
const partKey = (msgId: string, block: number) => `${msgId}:${block}`;

/** Items from the stored records, plus what the streaming draft needs to join them. */
export interface BaseItems {
  items: Item[];
  /** Content blocks already stored per API message id (the draft shows only the rest). */
  draftCompleted: Map<string, number>;
}

/**
 * The conversation as display items, with the streaming draft on top. Built in two layers so a
 * streamed token only rebuilds the last item: every other item (and part) keeps its identity, and
 * the memoized rows that show them don't re-render.
 */
export function buildItems(records: Record<string, ChatRecord>, order: string[], draft: Draft | null, running: boolean, pending?: PendingInput[]): Item[] {
  return withDraft(buildBaseItems(records, order, running, pending), draft);
}

// The transcript and the session panel build the same items from the same state: share the result.
let lastBase: { records: Record<string, ChatRecord>; order: string[]; running: boolean; pending?: PendingInput[]; base: BaseItems } | null = null;

/** Items from the stored records only (no draft). Pure; cached for the most recent input. */
export function buildBaseItems(records: Record<string, ChatRecord>, order: string[], running: boolean, pending?: PendingInput[]): BaseItems {
  if (lastBase && lastBase.records === records && lastBase.order === order && lastBase.running === running && lastBase.pending === pending) return lastBase.base;
  const base = computeBaseItems(records, order, running, pending);
  lastBase = { records, order, running, pending, base };
  return base;
}

function computeBaseItems(records: Record<string, ChatRecord>, order: string[], running: boolean, pending?: PendingInput[]): BaseItems {
  const items: Item[] = [];
  const results = new Map<string, ToolResultBlock>();
  const tools: Extract<Part, { kind: "tool" }>[] = [];
  const draftCompleted = new Map<string, number>();
  let current: Extract<Item, { kind: "assistant" }> | null = null;
  const usedKeys = new Set<string>();

  // Keys follow the API message, not the record: the streaming draft of a message and the stored
  // records it becomes get the same keys, so the row (and its parts) stay mounted when Codex
  // finishes: no flash, and keyboard focus stays where it was.
  const assistantItem = (fallbackKey: string, msgId: string | undefined, model: string | null) => {
    if (!current) {
      const wanted = msgId ? messageItemKey(msgId) : fallbackKey;
      const key = usedKeys.has(wanted) ? fallbackKey : wanted;
      usedKeys.add(key);
      current = { kind: "assistant", key, parts: [], model, streaming: false };
      items.push(current);
    }
    return current;
  };

  for (const uuid of order) {
    const r = records[uuid];
    if (!r) continue;
    if (r.type === "user") {
      if (r.isMeta || r.isCompactSummary) continue;
      const content = r.message?.content;
      if (Array.isArray(content) && content.some((b) => b.type === "tool_result")) {
        for (const b of content) if (b.type === "tool_result") results.set((b as ToolResultBlock).tool_use_id, b as ToolResultBlock);
        continue;
      }
      const legacy = !r.optimistic && !("turnId" in r) && r.entrypoint !== "antigravity";
      const context = (text: string) => legacy && /^<(system-reminder|local-command-caveat|local-command-stderr)>[\s\S]*<\/\1>$/.test(text.trim());
      const visible = Array.isArray(content) ? content.filter((b) => b.type !== "text" || !("text" in b) || !context(String(b.text))) : content;
      const text = textOf(visible);
      const images = Array.isArray(content) ? (content.filter((b) => b.type === "image") as ImageBlock[]) : [];
      if (!images.length && (!text.trim() || context(text))) continue;
      if (legacy && !images.length && text.startsWith(INTERRUPTED)) {
        current = null;
        items.push({ kind: "notice", key: uuid, tone: "muted", text: "Interrupted" });
        continue;
      }
      const stdout = legacy && !images.length && /^<local-command-stdout>(?:(?!<\/local-command-stdout>)[\s\S])*<\/local-command-stdout>$/.test(text.trim()) ? tag(text, "local-command-stdout") : null;
      if (stdout !== null) {
        if (stdout) items.push({ kind: "notice", key: uuid, tone: "muted", text: stdout, pre: true });
        continue;
      }
      const command = legacy && !images.length ? parseCommand(text) : null;
      current = null;
      items.push({ kind: "user", key: uuid, uuid, text: command ?? text, images, pending: !!r.optimistic, command });
      continue;
    }
    if (r.type === "assistant") {
      const content = r.message?.content;
      if (!Array.isArray(content)) continue;
      const msgId = r.message?.id;
      // This record's blocks continue the message's numbering (a message spans several records).
      const firstBlock = msgId ? (draftCompleted.get(msgId) ?? 0) : 0;
      if (msgId) draftCompleted.set(msgId, firstBlock + content.length);
      // Synthetic messages ("No response requested.") and API error text are shown as notices.
      if (r.message?.model === "<synthetic>") {
        const t = textOf(content);
        if (t) items.push({ kind: "notice", key: uuid, tone: "muted", text: t });
        continue;
      }
      const item = assistantItem(uuid, msgId, r.message?.model ?? null);
      let review = r.team;
      content.forEach((b, i) => {
        const key = msgId ? partKey(msgId, firstBlock + i) : `${uuid}:${i}`;
        if (b.type === "text") {
          const text = (b as { text: string }).text;
          if (text.trim()) {
            const team = review;
            review = undefined;
            item.parts.push({ kind: "text", key, text: team?.answer || text, streaming: false, ...(team && { team, original: text }) });
          }
        } else if (b.type === "thinking" || b.type === "redacted_thinking") {
          item.parts.push({ kind: "thinking", key, text: (b as { thinking?: string }).thinking ?? "", streaming: false });
        } else if (b.type === "tool_use") {
          const t = b as ToolUseBlock;
          if (t.name === "ExitPlanMode" && r.planOutcome && !results.has(t.id)) {
            results.set(t.id, { type: "tool_result", tool_use_id: t.id, is_error: r.planOutcome === "rejected" });
          }
          const part = { kind: "tool" as const, key, id: t.id, name: t.name, input: t.input ?? {}, result: null, status: "running" as ToolStatus };
          tools.push(part);
          item.parts.push(part);
        }
      });
      continue;
    }
    if (r.type === "system") {
      if (r.subtype === "compact_boundary") {
        current = null;
        items.push({ kind: "divider", key: uuid, label: "Conversation compacted" });
      } else if (r.subtype === "api_error") {
        items.push({ kind: "notice", key: uuid, tone: "error", text: r.content || "The API returned an error." });
      } else if (r.content) {
        items.push({ kind: "notice", key: uuid, tone: "muted", text: r.content, pre: r.subtype === "local_command" });
      }
    }
  }

  let latestTodo: Extract<Part, { kind: "tool" }> | null = null;
  for (const t of tools) {
    const res = results.get(t.id);
    t.result = res ?? null;
    const active = t.name === "ExitPlanMode" ? pending?.some((p) => p.kind === "plan" && p.toolUseId === t.id) : running;
    t.status = res ? (res.is_error ? "error" : "done") : active ? "running" : "stopped";
    if (t.name === "TodoWrite") {
      if (latestTodo) latestTodo.superseded = true;
      latestTodo = t;
    }
  }
  return { items, draftCompleted };
}

/** Adds the streaming draft's unfinished blocks. Never mutates `base`: unchanged items stay identical. */
export function withDraft(base: BaseItems, draft: Draft | null): Item[] {
  if (!draft) return base.items;
  const done = base.draftCompleted.get(draft.messageId) ?? 0;
  const pending = draft.blocks.slice(done).filter(Boolean);
  if (!pending.length) return base.items;
  const parts: Part[] = pending.flatMap((b, i): Part[] => {
    const key = partKey(draft.messageId, done + i);
    if (b.type === "text") return [{ kind: "text", key, text: b.text, streaming: !b.done }];
    if (b.type === "thinking") return [{ kind: "thinking", key, text: b.text, streaming: !b.done }];
    if (b.type === "tool_use") return [{ kind: "tool", key, id: b.id ?? key, name: b.name ?? "tool", input: {}, inputStreaming: b.text, result: null, status: "running" }];
    return [];
  });
  const last = base.items[base.items.length - 1];
  if (last?.kind === "assistant") {
    return [...base.items.slice(0, -1), { ...last, streaming: true, parts: [...last.parts, ...parts] }];
  }
  return [...base.items, { kind: "assistant", key: messageItemKey(draft.messageId), parts, model: null, streaming: true }];
}
