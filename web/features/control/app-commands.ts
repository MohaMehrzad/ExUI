// Codex's interactive-only slash commands (not available in SDK mode) open the matching
// Control Center page instead.

import type { CommandInfo } from "@/lib/types";
import { controlHref, type SectionId } from "@/features/control/nav";

const APP_COMMANDS: { name: string; description: string; section: SectionId }[] = [
  { name: "mcp", description: "Manage MCP servers", section: "mcp" },
  { name: "permissions", description: "Sandbox, approval policy and rules", section: "permissions" },
  { name: "hooks", description: "Commands that run on events", section: "hooks" },
  { name: "plugin", description: "Install and manage plugins", section: "plugins" },
  { name: "agents", description: "Manage subagents", section: "agents" },
  { name: "memory", description: "Edit AGENTS.md and memories", section: "memory" },
  { name: "skills", description: "Manage reusable skills", section: "skills" },
  { name: "config", description: "Settings", section: "models" },
  { name: "model", description: "Choose how Codex responds", section: "models" },
  { name: "usage", description: "Plan limits and session history", section: "usage" },
  { name: "login", description: "Sign in to Codex", section: "account" },
  { name: "logout", description: "Sign out of Codex", section: "account" },
  { name: "doctor", description: "Check your setup", section: "advanced" },
  { name: "status", description: "Background sessions", section: "background" },
];

/** App commands the CLI doesn't provide itself, shaped like CLI commands for the slash menu. */
export function appCommands(cliCommands: CommandInfo[]): CommandInfo[] {
  const taken = new Set(cliCommands.filter((c) => !c.skill).map((c) => c.name));
  return APP_COMMANDS.filter((c) => !taken.has(c.name)).map((c) => ({ name: c.name, description: `${c.description} — opens Control Center` }));
}

/** Where `/name` should go, or null when it's a normal CLI command. */
export function appCommandHref(text: string, cliCommands: CommandInfo[], project: string | null): string | null {
  const m = /^\/([\w-]+)\s*$/.exec(text.trim());
  if (!m || cliCommands.some((c) => !c.skill && c.name === m[1])) return null;
  const cmd = APP_COMMANDS.find((c) => c.name === m[1]);
  return cmd ? controlHref(cmd.section, project) : null;
}
