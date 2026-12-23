export function basename(path: string | null | undefined): string {
  if (!path) return "";
  const parts = path.replace(/\/+$/, "").split("/");
  return parts[parts.length - 1] || "/";
}

/** `/Users/me/Projects/x` → `~/Projects/x` (home is detected from the path shape). */
export function shortPath(path: string | null | undefined): string {
  if (!path) return "";
  return path.replace(/^\/Users\/[^/]+(?=\/|$)/, "~");
}

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

export function relativeTime(iso: string | number | null | undefined, now = Date.now()): string {
  if (!iso) return "";
  const t = typeof iso === "number" ? iso : Date.parse(iso);
  if (Number.isNaN(t)) return "";
  const d = Math.max(0, now - t);
  if (d < MINUTE) return "now";
  if (d < HOUR) return `${Math.floor(d / MINUTE)}m`;
  if (d < DAY) return `${Math.floor(d / HOUR)}h`;
  if (d < 7 * DAY) return `${Math.floor(d / DAY)}d`;
  const date = new Date(t);
  const sameYear = date.getFullYear() === new Date(now).getFullYear();
  return date.toLocaleDateString(undefined, { month: "short", day: "numeric", ...(sameYear ? {} : { year: "numeric" }) });
}

/**
 * A past moment for a sentence: "just now", "5m ago", "3h ago", "2d ago", then the date ("Dec 1").
 * `relativeTime` is the compact form for lists ("now", "5m"); never append "ago" to it.
 */
export function timeAgo(iso: string | number | null | undefined, now = Date.now()): string {
  const short = relativeTime(iso, now);
  if (!short) return "";
  if (short === "now") return "just now";
  return /^\d+[mhd]$/.test(short) ? `${short} ago` : short;
}

/** `plural(1, "session")` → "1 session"; `plural(3, "session")` → "3 sessions". */
export function plural(n: number, one: string, many = `${one}s`): string {
  return `${n.toLocaleString()} ${n === 1 ? one : many}`;
}

export function formatCost(usd: number | null | undefined): string {
  if (usd === null || usd === undefined) return "";
  if (usd === 0) return "$0";
  if (usd < 0.01) return "<$0.01";
  return `$${usd.toFixed(usd < 10 ? 2 : 0)}`;
}

export function formatDuration(ms: number): string {
  const s = Math.floor(ms / 1000);
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m}m ${s % 60}s`;
  return `${Math.floor(m / 60)}h ${m % 60}m`;
}

export function formatTokens(n: number): string {
  if (n < 1000) return String(n);
  if (n < 1_000_000) return `${(n / 1000).toFixed(n < 10_000 ? 1 : 0)}k`;
  return `${(n / 1_000_000).toFixed(1)}M`;
}

export { useModKey } from "@/lib/client-values";

export function guessDeviceName(): string {
  if (typeof navigator === "undefined") return "Browser";
  const ua = navigator.userAgent;
  const standalone = typeof matchMedia !== "undefined" && matchMedia("(display-mode: standalone)").matches;
  const kind = /iPhone/.test(ua) ? "iPhone" : /iPad/.test(ua) ? "iPad" : /Android/.test(ua) ? "Android" : /Mac/.test(ua) ? "Mac" : "Computer";
  const app = standalone ? "app" : /Safari/.test(ua) && !/Chrome/.test(ua) ? "Safari" : /Chrome/.test(ua) ? "Chrome" : /Firefox/.test(ua) ? "Firefox" : "browser";
  return `${kind} · ${app}`;
}

export const MODE_LABELS: Record<string, string> = {
  default: "Workspace",
  acceptEdits: "No prompts",
  plan: "Plan mode",
  dontAsk: "Read-only",
  bypassPermissions: "Full access",
};

export const MODE_HELP: Record<string, string> = {
  default: "Write in the workspace. Ask to go beyond it.",
  acceptEdits: "Write in the workspace. Deny escalation.",
  plan: "Discuss the task and propose a plan.",
  dontAsk: "Inspect files. Deny writes and escalation.",
  bypassPermissions: "No sandbox or approval checks.",
};

/** Shift+Tab never grants unsandboxed access. */
export const MODE_CYCLE = ["default", "acceptEdits", "plan", "dontAsk"];
