// What a permission request could do that is hard to undo, in plain words. Shown on the card so a
// quick "Allow" on the phone is still an informed one. A heuristic over the command text: it
// flags, it never decides (Codex's own rules and your answer do).

export type RiskLevel = "routine" | "caution" | "danger";

export interface Risk {
  level: RiskLevel;
  /** Short reasons, most serious first ("Deletes files recursively"). */
  reasons: string[];
  /** File edits inside the project can be undone from the session panel (Changes → Rewind). */
  reversible: boolean;
}

interface Pattern {
  re: RegExp;
  level: Exclude<RiskLevel, "routine">;
  reason: string;
}

// Matched against the command with quoted strings blanked out, so `echo "rm -rf /"` isn't flagged.
const BASH_PATTERNS: Pattern[] = [
  { re: /\brm\s+(-[a-zA-Z]*[rR][a-zA-Z]*|--recursive)\b/, level: "danger", reason: "Deletes files recursively" },
  { re: /\b(curl|wget)\b[^|;&]*\|\s*(sudo\s+)?(ba|z|fi|da)?sh\b/, level: "danger", reason: "Runs a script straight from the internet" },
  { re: /\bgit\s+push\b[^;&|]*(\s-f\b|\s--force\b|\s--force-with-lease\b|\s\+\S)/, level: "danger", reason: "Force-pushes (rewrites history others may have)" },
  { re: /\bgit\s+reset\s+--hard\b/, level: "danger", reason: "Throws away uncommitted work (git reset --hard)" },
  { re: /\bgit\s+clean\s+-[a-zA-Z]*f/, level: "danger", reason: "Deletes untracked files (git clean)" },
  { re: /\bgit\s+(checkout|restore)\s+(--\s+)?\.(\s|$)/, level: "danger", reason: "Discards uncommitted changes" },
  { re: /\bsudo\b/, level: "danger", reason: "Runs as administrator (sudo)" },
  { re: /\b(mkfs|diskutil\s+(erase|partition)|dd\s+[^;&|]*\bof=)/, level: "danger", reason: "Writes to a disk directly" },
  { re: /\bchmod\s+(-R\s+)?[0-7]*7[0-7]{2}\b|\bchmod\s+-R\b/, level: "caution", reason: "Changes file permissions" },
  { re: /\b(npm|pnpm|yarn)\s+publish\b|\bcargo\s+publish\b|\bgh\s+release\s+create\b|\btwine\s+upload\b/, level: "danger", reason: "Publishes a package or release" },
  { re: /\bgit\s+push\b/, level: "caution", reason: "Pushes to a remote" },
  { re: /\bgh\s+(pr\s+(create|merge)|issue\s+create|repo\s+(create|delete))\b/, level: "caution", reason: "Changes something on GitHub" },
  { re: /\b(drop\s+(table|database|schema)|truncate\s+table)\b/i, level: "danger", reason: "Drops database data" },
  { re: /\b(kubectl\s+delete|terraform\s+(apply|destroy)|docker\s+(system\s+prune|rm\s+-f))\b/, level: "danger", reason: "Changes or deletes infrastructure" },
  { re: /\b(npm|pnpm|yarn)\s+(i|install|add)\b|\bpip3?\s+install\b|\bbrew\s+install\b|\bcargo\s+install\b/, level: "caution", reason: "Installs software" },
  { re: /(^|[^<>])>\s*\/(etc|usr|System|Library)\//, level: "danger", reason: "Writes into system folders" },
  { re: /\b(curl|wget|http|nc)\b/, level: "caution", reason: "Reaches the network" },
  { re: /\bkill(all)?\b|\bpkill\b|\blaunchctl\s+(unload|bootout|remove)\b/, level: "caution", reason: "Stops other programs" },
];

const EDIT_TOOLS = new Set(["Edit", "MultiEdit", "Write", "NotebookEdit"]);

/** The command with the contents of quoted strings removed (they are data, not commands). */
export function unquoted(command: string): string {
  return command.replace(/'[^']*'|"(?:\\.|[^"\\])*"/g, "''");
}

function insideFolder(path: string, folder: string | null): boolean {
  if (!folder) return true;
  const f = folder.replace(/\/+$/, "");
  return path === f || path.startsWith(`${f}/`);
}

const rank: Record<RiskLevel, number> = { routine: 0, caution: 1, danger: 2 };

export function assessRisk(toolName: string, input: Record<string, unknown>, cwd: string | null): Risk {
  const reasons: { level: Exclude<RiskLevel, "routine">; reason: string }[] = [];
  let reversible = false;
  if (toolName === "Bash") {
    const raw = typeof input.command === "string" ? input.command : "";
    // Codex often wraps the actual command in /bin/zsh -lc '…'. The payload
    // in this position is code, in contrast to quoted arguments passed to echo.
    const wrapped = /^\s*(?:\S*\/)?(?:ba|z|da|fi)?sh\s+-[a-z]*c\s+(['"])([\s\S]*)\1\s*$/.exec(raw);
    const command = unquoted(wrapped?.[2] ?? raw);
    if (!raw || input.permissions || input.network) reasons.push({ level: "danger", reason: "Requires extra access or has no command preview" });
    for (const p of BASH_PATTERNS) {
      if (p.re.test(command) && !reasons.some((r) => r.reason === p.reason)) reasons.push({ level: p.level, reason: p.reason });
    }
    // A stronger git push reason makes the plain one redundant.
    if (reasons.some((r) => r.reason.startsWith("Force-pushes"))) {
      const i = reasons.findIndex((r) => r.reason === "Pushes to a remote");
      if (i >= 0) reasons.splice(i, 1);
    }
  } else if (toolName === "Permissions") {
    reasons.push({ level: "danger", reason: "Grants additional permissions for the current turn" });
  } else if (toolName === "Edit" && Object.hasOwn(input, "changes")) {
    const changes = Array.isArray(input.changes) ? input.changes : [];
    if (!changes.length) reasons.push({ level: "danger", reason: "No patch preview" });
    if (changes.some((c) => c?.kind?.type === "delete")) reasons.push({ level: "danger", reason: "Deletes files" });
    const paths = changes.flatMap((c) => [c?.path, c?.kind?.move_path]).filter((p): p is string => typeof p === "string");
    if (paths.some((path) => path.split("/").includes("..") || (path.startsWith("/") && !insideFolder(path, cwd)))) {
      reasons.push({ level: "danger", reason: "May change files outside this project" });
    }
  } else if (EDIT_TOOLS.has(toolName)) {
    const path = String(input.file_path ?? input.notebook_path ?? "");
    if (path && !insideFolder(path, cwd)) {
      const home = /^\/Users\/[^/]+\/(\.[^/]+)/.exec(path);
      reasons.push(home ? { level: "danger", reason: `Edits your settings (${home[1]})` } : { level: "caution", reason: "Edits a file outside this project" });
    } else {
      reversible = true;
    }
  }
  reasons.sort((a, b) => rank[b.level] - rank[a.level]);
  const level: RiskLevel = reasons[0]?.level ?? "routine";
  return { level, reasons: reasons.map((r) => r.reason), reversible };
}
