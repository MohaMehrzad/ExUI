// How often you allowed the same thing in a folder, so the card can suggest Codex's own
// "always allow" after the second time instead of asking forever. Kept on this device only.

import { unquoted } from "@/lib/risk";

const KEY = "exui-approvals";
/** Kinds of request remembered per folder (the least recently allowed are forgotten first). */
const MAX_PER_FOLDER = 200;

type Store = Record<string, Record<string, { n: number; at: number }>>;

function read(): Store {
  try {
    return JSON.parse(localStorage.getItem(KEY) ?? "{}") as Store;
  } catch {
    return {};
  }
}

/**
 * What counts as "the same request": the rule Codex suggested (`Bash(npm test:*)`), else the
 * tool and, for commands, their first two words.
 */
export function approvalKey(toolName: string, input: Record<string, unknown>, suggestion?: Record<string, unknown>): string {
  if (suggestion?.type === "addRules" && Array.isArray(suggestion.rules) && suggestion.rules.length) {
    const r = suggestion.rules[0] as { toolName?: string; ruleContent?: string };
    return `${r.toolName ?? toolName}(${r.ruleContent ?? ""})`;
  }
  if (suggestion?.type === "setMode" && typeof suggestion.mode === "string") return `mode:${suggestion.mode}`;
  if (toolName === "Bash" && typeof input.command === "string") {
    return `Bash:${unquoted(input.command).trim().split(/\s+/).slice(0, 2).join(" ")}`;
  }
  return toolName;
}

export function approvalCount(folder: string | null, key: string): number {
  return read()[folder ?? ""]?.[key]?.n ?? 0;
}

export function rememberApproval(folder: string | null, key: string, now = Date.now()) {
  const store = read();
  const f = (store[folder ?? ""] ??= {});
  f[key] = { n: (f[key]?.n ?? 0) + 1, at: now };
  const keys = Object.keys(f);
  if (keys.length > MAX_PER_FOLDER) {
    keys.sort((a, b) => f[a]!.at - f[b]!.at).slice(0, keys.length - MAX_PER_FOLDER).forEach((k) => delete f[k]);
  }
  try {
    localStorage.setItem(KEY, JSON.stringify(store));
  } catch {
    /* full or disabled: nothing remembered */
  }
}
