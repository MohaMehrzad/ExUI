"use client";

// Control Center navigation: `/control?section=<id>&project=<path>`. The URL is the state, so
// links, the back button and ⌘K all work.

import { useRouter, useSearchParams } from "next/navigation";
import { useCallback } from "react";

export type SectionId =
  | "overview"
  | "models"
  | "permissions"
  | "memory"
  | "mcp"
  | "plugins"
  | "agents"
  | "skills"
  | "hooks"
  | "usage"
  | "background"
  | "account"
  | "devices"
  | "appearance"
  | "advanced";

export const SECTION_IDS: readonly SectionId[] = [
  "overview",
  "models",
  "permissions",
  "memory",
  "mcp",
  "plugins",
  "agents",
  "skills",
  "hooks",
  "usage",
  "background",
  "account",
  "devices",
  "appearance",
  "advanced",
];

export function controlHref(section: SectionId, project?: string | null, extra?: Record<string, string>) {
  const p = new URLSearchParams({ section });
  if (project) p.set("project", project);
  for (const [k, v] of Object.entries(extra ?? {})) p.set(k, v);
  return `/control?${p.toString()}`;
}

export function useControlNav() {
  const params = useSearchParams();
  const router = useRouter();
  const raw = params.get("section");
  const section = (SECTION_IDS as readonly string[]).includes(raw ?? "") ? (raw as SectionId) : null;
  const project = params.get("project") || null;
  const go = useCallback(
    (to: SectionId, opts: { project?: string | null; extra?: Record<string, string>; replace?: boolean } = {}) => {
      const href = controlHref(to, opts.project === undefined ? project : opts.project, opts.extra);
      if (opts.replace) router.replace(href);
      else router.push(href);
    },
    [router, project],
  );
  const setProject = useCallback(
    (p: string | null) => {
      const next = new URLSearchParams(params.toString());
      if (p !== (params.get("project") || null)) next.delete("item");
      if (p) next.set("project", p);
      else next.delete("project");
      router.replace(`/control?${next.toString()}`);
    },
    [params, router],
  );
  return { section, project, go, setProject, params };
}
