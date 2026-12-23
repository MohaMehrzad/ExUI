"use client";

// The Control Center frame: grouped section list (left on desktop, a list page on phones), the
// "Applies to" switcher, and the selected section.

import { useQueryClient } from "@tanstack/react-query";
import clsx from "clsx";
import { ChevronLeft, ChevronRight, ShieldAlert } from "lucide-react";
import dynamic from "next/dynamic";
import Link from "next/link";
import { useEffect, useState, type ComponentType } from "react";
import { Select, SkeletonRows } from "@/components/control/kit";
import { ErrorBoundary } from "@/components/error-boundary";
import { usePageHeader } from "@/components/shell/header-slot";
import { Button } from "@/components/ui";
import { api } from "@/lib/api";
import { useControlEvents } from "@/lib/control/queries";
import { useWorkspaces } from "@/lib/queries";
import { useApp, useCan } from "@/lib/store";
import { errorMessage, toast } from "@/lib/toast";
import type { Workspace } from "@/lib/types";
import { controlHref, useControlNav, type SectionId } from "@/features/control/nav";
import { GROUPS, sectionDef } from "@/features/control/registry";

export { GROUPS, SECTIONS, sectionDef, type SectionDef } from "@/features/control/registry";

export interface SectionProps {
  project: string | null;
}

const loading = () => (
  <div className="glass-pane rounded-well border border-edge">
    <SkeletonRows rows={4} />
  </div>
);

const COMPONENTS: Record<SectionId, ComponentType<SectionProps>> = {
  overview: dynamic(() => import("@/features/control/sections/overview"), { loading }),
  models: dynamic(() => import("@/features/control/sections/models"), { loading }),
  permissions: dynamic(() => import("@/features/control/sections/permissions"), { loading }),
  memory: dynamic(() => import("@/features/control/sections/memory"), { loading }),
  mcp: dynamic(() => import("@/features/control/sections/mcp"), { loading }),
  plugins: dynamic(() => import("@/features/control/sections/plugins"), { loading }),
  agents: dynamic(() => import("@/features/control/sections/agents"), { loading }),
  skills: dynamic(() => import("@/features/control/sections/skills"), { loading }),
  hooks: dynamic(() => import("@/features/control/sections/hooks"), { loading }),
  usage: dynamic(() => import("@/features/control/sections/usage"), { loading }),
  background: dynamic(() => import("@/features/control/sections/background"), { loading }),
  account: dynamic(() => import("@/features/control/sections/account"), { loading }),
  devices: dynamic(() => import("@/features/control/sections/devices"), { loading }),
  appearance: dynamic(() => import("@/features/control/sections/appearance"), { loading }),
  advanced: dynamic(() => import("@/features/control/sections/advanced"), { loading }),
};

function SectionNav({ active, project }: { active: SectionId | null; project: string | null }) {
  return (
    <nav aria-label="Control Center" className="space-y-4">
      {GROUPS.map((g, i) => (
        <div key={i}>
          {g.label && <p className="mb-1 px-2.5 text-xs font-medium text-fg-muted">{g.label}</p>}
          <ul>
            {g.items.map((s) => (
              <li key={s.id}>
                <Link
                  href={controlHref(s.id, project)}
                  aria-current={active === s.id ? "page" : undefined}
                  className={clsx(
                    "flex h-8 items-center gap-2.5 rounded-control px-2.5 text-[13.5px] outline-none transition-colors focus-visible:ring-2 focus-visible:ring-accent",
                    active === s.id ? "bg-press font-medium text-fg" : "text-fg-muted hover:bg-hover hover:text-fg",
                  )}
                >
                  <s.icon className="size-4 shrink-0" aria-hidden />
                  <span className="truncate">{s.label}</span>
                </Link>
              </li>
            ))}
          </ul>
        </div>
      ))}
    </nav>
  );
}

/** Phone: the section list as its own page (like iOS Settings). */
function SectionList({ project }: { project: string | null }) {
  return (
    <div className="space-y-5">
      {GROUPS.map((g, i) => (
        <div key={i}>
          {g.label && <p className="mb-1.5 px-1 text-xs font-medium text-fg-muted">{g.label}</p>}
          <ul className="glass-pane overflow-hidden rounded-well border border-edge">
            {g.items.map((s) => (
              <li key={s.id} className="border-b border-edge last:border-0">
                <Link href={controlHref(s.id, project)} className="flex items-center gap-3 px-3.5 py-3 active:bg-hover">
                  <span className="flex size-7 shrink-0 items-center justify-center rounded-control bg-hover text-fg-muted">
                    <s.icon className="size-4" aria-hidden />
                  </span>
                  <span className="min-w-0 flex-1">
                    <span className="block text-[14px] font-medium">{s.label}</span>
                    <span className="block truncate text-[12.5px] text-fg-muted">{s.blurb}</span>
                  </span>
                  <ChevronRight className="size-4 shrink-0 text-fg-faint" aria-hidden />
                </Link>
              </li>
            ))}
          </ul>
        </div>
      ))}
    </div>
  );
}

/** "Applies to": All projects (your settings) or one project folder. */
export function ScopeSwitcher({ project, onChange }: { project: string | null; onChange(p: string | null): void }) {
  const { data: workspaces } = useWorkspaces();
  const options = (workspaces ?? []).filter((w) => w.exists);
  const known = !project || options.some((w) => w.path === project);
  return (
    <div className="mb-5 flex flex-wrap items-center gap-2">
      <label htmlFor="cc-scope" className="text-[12.5px] text-fg-muted">
        Applies to
      </label>
      <Select id="cc-scope" value={project ?? ""} onChange={(e) => onChange(e.target.value || null)} className="!h-8 w-auto max-w-[min(420px,100%)] !text-[13px]">
        <option value="">All projects</option>
        {!known && project && <option value={project}>{project}</option>}
        {options.map((w) => (
          <option key={w.path} value={w.path} title={w.displayPath}>
            {w.name} — {w.displayPath}
          </option>
        ))}
      </Select>
    </div>
  );
}

/**
 * A project's setup is read by starting Codex in it, which runs the project's hooks, MCP
 * servers and settings — so an untrusted folder has to be trusted first (the server enforces it).
 */
function TrustGate({ folder }: { folder: Workspace }) {
  const qc = useQueryClient();
  const canTrust = useCan("trust_folder");
  const [busy, setBusy] = useState(false);
  const trust = async () => {
    setBusy(true);
    try {
      await api.patch("/api/workspaces", { path: folder.path, trusted: true });
      await qc.invalidateQueries({ queryKey: ["workspaces"] });
      await qc.invalidateQueries({ queryKey: ["control"] });
    } catch (e) {
      toast.error("Couldn't trust this folder", errorMessage(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <section aria-labelledby="trust-gate-title" className="glass-pane rounded-well border border-warn/40 p-5">
      <div className="flex items-start gap-3">
        <ShieldAlert className="mt-0.5 size-5 shrink-0 text-warn" aria-hidden />
        <div className="min-w-0">
          <h2 id="trust-gate-title" className="text-[15px] font-semibold">
            Trust {folder.name} first?
          </h2>
          <p className="mt-1 text-[13.5px] leading-relaxed text-fg-muted">
            To show this folder&apos;s setup, ExUI asks Codex, which starts in the folder and runs its hooks, MCP servers and settings. Only trust folders whose files you trust.
          </p>
          <p className="mt-1.5 break-all font-mono text-[12px] text-fg-faint">{folder.displayPath}</p>
          {canTrust ? (
            <Button className="mt-4" variant="primary" loading={busy} onClick={trust}>
              Trust this folder
            </Button>
          ) : (
            <p className="mt-3 text-[12.5px] text-fg-muted">This device is set to View only. Trust the folder on your Mac first.</p>
          )}
        </div>
      </div>
    </section>
  );
}

export function ControlCenter() {
  const { section, project, setProject } = useControlNav();
  useControlEvents();
  const active = section ?? "overview";
  const def = sectionDef(active);
  const canConfigure = useApp((s) => s.me?.can.includes("configure") === true);
  const restricted = !canConfigure && ["models", "permissions", "memory", "hooks", "skills", "agents", "plugins", "mcp", "advanced", "account"].includes(active);
  const Component = COMPONENTS[active];
  const { data: workspaces } = useWorkspaces();
  const scopedProject = def.scoped ? project : null;
  const folder = scopedProject ? workspaces?.find((w) => w.path === scopedProject) : undefined;

  usePageHeader(
    <div className="flex min-w-0 items-center gap-1.5 px-1 text-[14px]">
      <Link href="/control" className={clsx("font-medium", section && "hidden text-fg-muted hover:text-fg @2xl/workspace:inline")}>
        Control Center
      </Link>
      {section && (
        <>
          <ChevronRight className="hidden size-3.5 text-fg-faint @2xl/workspace:block" aria-hidden />
          <span className="truncate font-medium">{def.label}</span>
        </>
      )}
    </div>,
  );

  useEffect(() => {
    document.title = section ? `${def.label} · Control Center` : "Control Center";
  }, [section, def.label]);

  return (
    <div className="flex min-h-0 flex-1">
      {/* The section nav shows whenever the workspace has room for it (whatever the window or sidebar). */}
      <aside className="hidden w-[232px] shrink-0 overflow-y-auto border-r border-edge px-3 py-4 @2xl/workspace:block">
        <SectionNav active={active} project={project} />
      </aside>
      <div className="min-h-0 flex-1 overflow-y-auto">
        <div className="mx-auto w-full max-w-3xl px-4 pb-24 pt-4 @2xl/workspace:px-8 @2xl/workspace:pt-7">
          {/* Narrow: the list first, then one section at a time (like iOS Settings). */}
          <div className={clsx("@2xl/workspace:hidden", section && "hidden")}>
            <h1 className="mb-4 text-[24px] font-semibold tracking-[-0.015em]">Control Center</h1>
            <SectionList project={project} />
          </div>
          <div className={clsx(!section && "hidden @2xl/workspace:block")}>
            {section && (
              <Link href={project ? `/control?project=${encodeURIComponent(project)}` : "/control"} className="-ml-1 mb-3 inline-flex items-center gap-0.5 rounded-md px-1 py-0.5 text-[13px] text-accent @2xl/workspace:hidden">
                <ChevronLeft className="size-4" aria-hidden /> Control Center
              </Link>
            )}
            {def.scoped && <ScopeSwitcher project={project} onChange={setProject} />}
            {restricted ? (
              <section className="glass-pane rounded-well border border-edge p-5">
                <h2 className="text-[15px] font-semibold">View only</h2>
                <p className="mt-2 text-[13px] text-fg-muted">Open these controls on your Mac, or allow full control under Devices.</p>
              </section>
            ) : scopedProject && !workspaces ? (
              loading()
            ) : folder && !folder.trusted ? (
              <TrustGate folder={folder} />
            ) : (
              <ErrorBoundary what="This page" resetKey={`${active}:${scopedProject ?? ""}`}>
                <Component key={`${active}:${scopedProject ?? ""}`} project={scopedProject} />
              </ErrorBoundary>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}
