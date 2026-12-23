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
      { id: "models", label: "Model & behavior", icon: Cpu, blurb: "Model, reasoning, responses and web search", scoped: true, keywords: "effort reasoning verbosity summary web search" },
      { id: "permissions", label: "Permissions", icon: ShieldCheck, blurb: "What Codex may do without asking", scoped: true, keywords: "allow deny ask mode sandbox folders auto" },
      { id: "memory", label: "Memory", icon: Brain, blurb: "AGENTS.md instructions and saved memories", scoped: true, keywords: "AGENTS.md instructions rules" },
    ],
  },
  {
    label: "Extend",
    items: [
      { id: "mcp", label: "MCP servers", icon: Plug, blurb: "Tools and data from other apps", scoped: true, keywords: "mcp server tools oauth connectors" },
      { id: "plugins", label: "Plugins", icon: Puzzle, blurb: "Install, update and configure plugins", scoped: false, keywords: "marketplace install" },
      { id: "agents", label: "Agents", icon: Bot, blurb: "Subagents Codex can hand work to", scoped: true, keywords: "subagent" },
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
      { id: "account", label: "Account", icon: UserRound, blurb: "Sign in and plan", scoped: false, keywords: "login logout" },
      { id: "devices", label: "Devices", icon: MonitorSmartphone, blurb: "Phones and computers that can use ExUI", scoped: false, keywords: "phone remote tailscale" },
      { id: "appearance", label: "Appearance", icon: Palette, blurb: "Theme, notifications, install as app", scoped: false, keywords: "dark light theme notifications" },
      { id: "advanced", label: "Advanced", icon: SlidersHorizontal, blurb: "ExUI and Codex updates, environment and health", scoped: true, keywords: "automatic updates version doctor terminal toml settings" },
    ],
  },
];

export const SECTIONS: SectionDef[] = GROUPS.flatMap((g) => g.items);

export function sectionDef(id: SectionId): SectionDef {
  const found = SECTIONS.find((s) => s.id === id) ?? SECTIONS.find((s) => s.id === "overview");
  if (!found) throw new Error(`unknown section ${id}`);
  return found;
}
