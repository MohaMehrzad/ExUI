import { diffLines } from "diff";

type Stats = { added: number; removed: number };

/** Below this many characters, diffing is cheaper than remembering. */
const CACHE_FROM_CHARS = 4_000;
const CACHE_ENTRIES = 1_000;
/** old text → new text → stats. A finished edit never changes, but its stats are asked for often. */
const cache = new Map<string, Map<string, Stats>>();
let cached = 0;

/** Lines added and removed going from `oldText` to `newText`. */
export function diffStats(oldText: string, newText: string): Stats {
  if (oldText.length + newText.length < CACHE_FROM_CHARS) return computeStats(oldText, newText);
  const hit = cache.get(oldText)?.get(newText);
  if (hit) return { ...hit };
  const stats = computeStats(oldText, newText);
  if (cached >= CACHE_ENTRIES) {
    cache.clear();
    cached = 0;
  }
  let byNew = cache.get(oldText);
  if (!byNew) cache.set(oldText, (byNew = new Map()));
  byNew.set(newText, stats);
  cached += 1;
  return { ...stats };
}

function computeStats(oldText: string, newText: string): Stats {
  let added = 0;
  let removed = 0;
  for (const part of diffLines(oldText, newText)) {
    const n = part.count ?? part.value.split("\n").length - 1;
    if (part.added) added += n;
    else if (part.removed) removed += n;
  }
  return { added, removed };
}

/** A final newline terminates the last line. */
export const lineCount = (text: string) => (text ? text.replace(/\n$/, "").split("\n").length : 0);
