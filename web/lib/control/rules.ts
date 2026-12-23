// Permission rules: `Tool` or `Tool(pattern)`, e.g. `Bash(npm test:*)`, `Edit(src/**)`,
// `WebFetch(domain:example.com)`, `mcp__github__create_issue`. Parsing, formatting and a
// plain-language description for the UI.

export type RuleBehavior = "allow" | "ask" | "deny";

export interface ParsedRule {
  tool: string;
  pattern: string | null;
}

/** Tools with a pattern, the way people use them most. */
export const RULE_TOOLS: { tool: string; label: string; patternLabel: string; placeholder: string; help: string }[] = [
  { tool: "Bash", label: "Run a command", patternLabel: "Command", placeholder: "npm test:*", help: "End with :* to match anything after it, e.g. git diff:*" },
  { tool: "Edit", label: "Edit files", patternLabel: "Files", placeholder: "src/**", help: "A path or glob, relative to the project: src/**, ./docs/*.md" },
  { tool: "Read", label: "Read files", patternLabel: "Files", placeholder: "~/notes/**", help: "A path or glob. ~/ is your home folder, // an absolute path." },
  { tool: "WebFetch", label: "Fetch web pages", patternLabel: "Website", placeholder: "domain:docs.example.com", help: "domain:example.com" },
  { tool: "WebSearch", label: "Search the web", patternLabel: "", placeholder: "", help: "" },
  { tool: "mcp", label: "Use an MCP tool", patternLabel: "Server and tool", placeholder: "mcp__github__create_issue", help: "mcp__server (any tool) or mcp__server__tool" },
  { tool: "other", label: "Another tool", patternLabel: "Rule", placeholder: "NotebookEdit", help: "Any rule Codex understands, e.g. Task, NotebookEdit, Skill(name)" },
];

export function parseRule(rule: string): ParsedRule | null {
  const s = rule.trim();
  if (!s) return null;
  const open = s.indexOf("(");
  if (open < 0) return /^[A-Za-z_][\w-]*$/.test(s) ? { tool: s, pattern: null } : null;
  if (!s.endsWith(")") || open === 0) return null;
  const tool = s.slice(0, open);
  const pattern = s.slice(open + 1, -1);
  if (!/^[A-Za-z_][\w-]*$/.test(tool)) return null;
  return { tool, pattern };
}

export function formatRule(tool: string, pattern: string | null | undefined): string {
  const p = (pattern ?? "").trim();
  return p ? `${tool}(${p})` : tool;
}

/** Plain-language summary: { prefix, emphasis } like Codex's own descriptions. */
export function describeRule(rule: string): { prefix: string; emphasis: string } {
  const parsed = parseRule(rule);
  if (!parsed) return { prefix: "", emphasis: rule };
  const { tool, pattern } = parsed;
  if (tool.startsWith("mcp__")) {
    const [, server, ...rest] = tool.split("__");
    return rest.length ? { prefix: `Use ${rest.join("__")} from `, emphasis: server ?? "" } : { prefix: "Any tool from MCP server ", emphasis: server ?? "" };
  }
  if (pattern === null || pattern === "" || pattern === "*") return { prefix: tool === "Bash" ? "Any command" : `Any use of ${tool}`, emphasis: "" };
  switch (tool) {
    case "Bash": {
      const prefix = pattern.endsWith(":*") ? pattern.slice(0, -2) : pattern.endsWith(" *") ? pattern.slice(0, -2) : null;
      return prefix !== null ? { prefix: "Commands starting with ", emphasis: prefix } : { prefix: "The command ", emphasis: pattern };
    }
    case "Edit":
    case "Write":
    case "MultiEdit":
      return { prefix: "Editing ", emphasis: pattern };
    case "Read":
      return { prefix: "Reading ", emphasis: pattern };
    case "WebFetch":
      return pattern.startsWith("domain:") ? { prefix: "Fetching from ", emphasis: pattern.slice(7) } : { prefix: "Fetching ", emphasis: pattern };
    default:
      return { prefix: `${tool} `, emphasis: pattern };
  }
}

/** Why a rule can't be saved, or null. */
export function ruleError(rule: string): string | null {
  if (!rule.trim()) return "Enter a rule.";
  if (!parseRule(rule)) return "Use Tool or Tool(pattern), e.g. Bash(npm test:*).";
  const p = parseRule(rule);
  if (p?.tool === "Bash" && p.pattern !== null && p.pattern.includes(":*") && !p.pattern.endsWith(":*")) return ":* only works at the end of a command.";
  return null;
}
