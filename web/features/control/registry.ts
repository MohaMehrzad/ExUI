// The Control Center's sections: labels, icons and search keywords (no page code).

import {
  Bot,
  Brain,
  Cpu,
  Gauge,
  Layers,
  LayoutDashboard,
  MonitorSmartphone,
  Palette,
  Plug,
  Puzzle,
  ShieldCheck,
  SlidersHorizontal,
  UserRound,
  WandSparkles,
  Webhook,
  type LucideIcon,
} from "lucide-react";
import type { SectionId } from "@/features/control/nav";

export interface SectionDef {
  id: SectionId;
  label: string;
  icon: LucideIcon;
  /** One line for ⌘K and the phone list. */
  blurb: string;
  /** Shows the "Applies to" switcher. */
  scoped: boolean;
  /** Extra words ⌘K should match. */
  keywords?: string;
}

export const GROUPS: { label: string | null; items: SectionDef[] }[] = [
  {
    label: null,
    items: [{ id: "overview", label: "Overview", icon: LayoutDashboard, blurb: "Status, usage and anything that needs attention", scoped: false }],
  },
  {
    label: "Codex",
    items: [
      { id: "models", label: "Model & behavior", icon: Cpu, blurb: "Model, reasoning, responses and web search", scoped: true, keywords: "effort reasoning verbosity summary web search thinking response answer length developer instructions gpt" },
      { id: "permissions", label: "Permissions", icon: ShieldCheck, blurb: "What Codex may do without asking", scoped: true, keywords: "allow deny ask mode sandbox folders auto trust access approvals read only edit safety" },
      { id: "memory", label: "Memory", icon: Brain, blurb: "AGENTS.md instructions and saved memories", scoped: true, keywords: "AGENTS.md instructions rules remember forget notes" },
    ],
  },
  {
    label: "Extend",
    items: [
      { id: "mcp", label: "MCP servers", icon: Plug, blurb: "Tools and data from other apps", scoped: true, keywords: "mcp server tools oauth connectors" },
      { id: "plugins", label: "Plugins", icon: Puzzle, blurb: "Install, update and configure plugins", scoped: false, keywords: "marketplace install" },
      { id: "agents", label: "Agents", icon: Bot, blurb: "Agent team, executor and specialists", scoped: true, keywords: "subagent expert lead executor gpt gemini claude astra neon antigravity opus sonnet" },
      { id: "skills", label: "Skills", icon: WandSparkles, blurb: "Reusable workflows and instructions", scoped: true, keywords: "slash command skill" },
      { id: "hooks", label: "Hooks", icon: Webhook, blurb: "Run commands when things happen", scoped: true, keywords: "pretooluse posttooluse automation" },
    ],
  },
  {
    label: "Run",
    items: [
      { id: "usage", label: "Usage", icon: Gauge, blurb: "Plan limits and session history", scoped: false, keywords: "limits cost tokens" },
      { id: "background", label: "Background", icon: Layers, blurb: "Sessions running in the background", scoped: false, keywords: "bg agents" },
    ],
  },
  {
    label: "App",
    items: [
      { id: "account", label: "Account", icon: UserRound, blurb: "Sign in and plan", scoped: false, keywords: "login logout sign out subscription" },
      { id: "devices", label: "Devices", icon: MonitorSmartphone, blurb: "Phones and computers that can use ExUI", scoped: false, keywords: "phone remote tailscale computer approve pair view only revoke" },
      { id: "appearance", label: "Appearance", icon: Palette, blurb: "Theme, notifications, install as app", scoped: false, keywords: "dark light theme notifications colors glass solid transparency sound keyboard shortcuts text font size spacing code width density" },
      { id: "advanced", label: "Advanced", icon: SlidersHorizontal, blurb: "ExUI and Codex updates, environment and health", scoped: true, keywords: "automatic updates version doctor terminal toml settings repair troubleshoot diagnostics startup" },
    ],
  },
];

export const SECTIONS: SectionDef[] = GROUPS.flatMap((g) => g.items);

export function sectionDef(id: SectionId): SectionDef {
  const found = SECTIONS.find((s) => s.id === id) ?? SECTIONS.find((s) => s.id === "overview");
  if (!found) throw new Error(`unknown section ${id}`);
  return found;
}

export function availableSection(id: SectionId, canConfigure: boolean): boolean {
  return canConfigure || ["overview", "usage", "background", "devices", "appearance"].includes(id);
}

/** Search only the local settings index. Never include a project path or a setting value. */
export function matchingSections(search: string, canConfigure = true) {
  const words = search.toLowerCase().trim().split(/\s+/).filter(Boolean);
  if (!words.length && canConfigure) return GROUPS;
  return GROUPS.map((group) => ({
    ...group,
    items: group.items.filter((section) => {
      if (!availableSection(section.id, canConfigure)) return false;
      const match = [group.label, section.id, section.label, section.blurb, section.keywords].join(" ").toLowerCase();
      return words.every((word) => match.includes(word));
    }),
  })).filter((group) => group.items.length > 0);
}
