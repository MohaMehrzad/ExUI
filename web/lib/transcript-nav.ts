// Where j / k (messages) and ] / [ (tool calls) move to in the transcript. Pure: the transcript
// passes where focus is now (or, with nothing focused, the visible edge to start from).

import type { Item } from "@/lib/conversation";

export interface NavPosition {
  /** Index in the transcript's items. */
  index: number;
  /** A tool call inside that item. */
  toolId?: string;
}

const isMessage = (i: Item) => i.kind === "user" || i.kind === "assistant";

/** The next (1) or previous (-1) message after `from`. */
export function messageTarget(items: Item[], from: number, dir: 1 | -1): NavPosition | null {
  for (let i = from + dir; i >= 0 && i < items.length; i += dir) if (isMessage(items[i]!)) return { index: i };
  return null;
}

function toolPositions(items: Item[]) {
  const out: { index: number; order: number; toolId: string }[] = [];
  items.forEach((item, index) => {
    if (item.kind !== "assistant") return;
    let order = 0;
    for (const p of item.parts) if (p.kind === "tool") out.push({ index, order: order++, toolId: p.id });
  });
  return out;
}

/**
 * The next (1) or previous (-1) tool call. From a tool call, its neighbours (also inside the same
 * message); from a message or a visible edge, the first call at or after it going down, or the last
 * one before it going up.
 */
export function toolTarget(items: Item[], from: NavPosition, dir: 1 | -1): NavPosition | null {
  const all = toolPositions(items);
  const at = from.toolId ? all.find((p) => p.toolId === from.toolId) : undefined;
  const [index, order] = at ? [at.index, at.order] : [from.index, -1];
  const cmp = (p: { index: number; order: number }) => p.index - index || p.order - order;
  const hit = dir === 1 ? all.find((p) => cmp(p) > 0) : [...all].reverse().find((p) => cmp(p) < 0);
  return hit ? { index: hit.index, toolId: hit.toolId } : null;
}
