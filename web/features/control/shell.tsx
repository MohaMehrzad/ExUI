"use client";

// The Control Center frame: grouped section list (left on desktop, a list page on phones), the
// "Applies to" switcher, and the selected section.

import { useQueryClient } from "@tanstack/react-query";
import clsx from "clsx";
import { ChevronLeft, ChevronRight, Search, ShieldAlert, X } from "lucide-react";
import dynamic from "next/dynamic";
import Link from "next/link";
import { useEffect, useRef, useState, type ComponentType } from "react";
import { ErrorBox, Select, SkeletonRows } from "@/components/control/kit";
import { SearchGlass } from "@/components/glass";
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
import { availableSection, matchingSections, sectionDef } from "@/features/control/registry";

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

/** One directory for desktops and phones, including the current project in every link. */
function SectionNav({ active, project, canConfigure }: { canConfigure: boolean; active: SectionId | null; project: string | null }) {
  const [filter, setFilter] = useState("");
  const search = useRef<HTMLInputElement>(null);
  const results = useRef<HTMLDivElement>(null);
  const groups = matchingSections(filter, canConfigure);
  const count = groups.reduce((n, group) => n + group.items.length, 0);
  const clear = () => {
    setFilter("");
    search.current?.focus();
  };
  return (
    <nav aria-label="Control Center" className="flex min-h-0 flex-1 flex-col">
      <h1 className="mb-4 text-[1.85rem] font-semibold tracking-[-.04em] @3xl/workspace:hidden">Control Center</h1>
      <div data-glass-host="" className="settings-search mx-0.5 mb-4 flex shrink-0 items-center gap-2 rounded-full pl-3.5 pr-3 text-fg-muted">
        <SearchGlass filled={!!filter} />
        <Search className="size-4 shrink-0" aria-hidden />
        <input
          type="search" ref={search} value={filter}
          placeholder="Find a setting" aria-label="Find a setting"
          className="min-h-10 min-w-0 flex-1 text-sm text-fg outline-none placeholder:text-fg-faint pointer-coarse:text-base [&::-webkit-search-cancel-button]:hidden"
          onChange={(e) => {
            setFilter(e.target.value);
            if (results.current) results.current.scrollTop = 0;
          }}
          onKeyDown={(e) => {
            if (e.nativeEvent.isComposing) return;
            if (e.key === "Escape" && filter) {
              e.preventDefault();
              clear();
            } else if (e.key === "ArrowDown" || (e.key === "Enter" && filter.trim())) {
              const link = results.current?.querySelector("a");
              if (!link) return;
              e.preventDefault();
              if (e.key === "Enter") link.click();
              else link.focus();
            }
          }}
        />
        <button type="button" aria-label="Clear search" onClick={clear} data-glass-drop=""
          aria-hidden={!filter || undefined} disabled={!filter} className="clear-search">
          <X className="size-4" aria-hidden />
        </button>
      </div>
      <div ref={results} className="min-h-0 flex-1 space-y-4 overflow-y-auto overscroll-contain p-0.5 pb-8">
        <p role="status" className="sr-only">{filter && `${count} matching ${count === 1 ? "section" : "sections"}`}</p>
        {!count && (
          <div className="px-2 py-5 text-center text-sm text-fg-muted">
            <p>No settings found.</p>
            <p className="mt-1.5 text-[.82rem]">Try “theme” or “permissions”.</p>
            <Button variant="ghost" size="sm" className="mt-2" onClick={clear}>Show all settings</Button>
          </div>
        )}
        {groups.map((g) => (
          <div key={g.label ?? "overview"}>
            {g.label && <h2 className="mb-1.5 px-2.5 text-xs font-semibold tracking-normal text-fg-faint">{g.label}</h2>}
            <ul className="rounded-well border border-edge bg-(--pane-bg) @3xl/workspace:space-y-0.5 @3xl/workspace:border-0 @3xl/workspace:bg-transparent">
              {g.items.map((s) => (
                <li key={s.id} className="border-b border-edge last:border-0 @3xl/workspace:border-0">
                  <Link href={controlHref(s.id, project)}
                    aria-current={active === s.id ? "page" : undefined}
                    className="nav-item min-h-11 py-3 @3xl/workspace:min-h-9 @3xl/workspace:py-1.5 @3xl/workspace:pointer-coarse:min-h-11">
                    <s.icon className="size-[17px] shrink-0" aria-hidden />
                    <span className="min-w-0 flex-1">
                      <span className="block text-sm font-semibold @3xl/workspace:text-[.85rem] @3xl/workspace:font-[inherit]">{s.label}</span>
                      <span className="mt-0.5 block text-[.81rem] font-normal leading-relaxed text-fg-muted @3xl/workspace:hidden">{s.blurb}</span>
                    </span>
                    <ChevronRight className="size-4 shrink-0 text-fg-faint @3xl/workspace:hidden" aria-hidden />
                  </Link>
                </li>
              ))}
            </ul>
          </div>
        ))}
      </div>
    </nav>
  );
}

/** "Applies to": All projects (your settings) or one project folder. */
export function ScopeSwitcher({ project, onChange }: { project: string | null; onChange(p: string | null): void }) {
  const { data: workspaces } = useWorkspaces();
  const options = (workspaces ?? []).filter((w) => w.exists);
  const known = !project || options.some((w) => w.path === project);
  return (
    <div className="mb-5 flex flex-wrap items-center gap-2.5">
      <label htmlFor="cc-scope" className="text-[.82rem] font-semibold text-fg-muted">
        Applies to
      </label>
      <Select id="cc-scope" value={project ?? ""} onChange={(e) => onChange(e.target.value || null)} className="w-auto max-w-[min(420px,100%)] rounded-full">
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
            Opening project settings starts Codex in this folder. Its hooks and connected tools can run commands on your Mac. Continue only if you trust the files here.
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
  const restricted = !availableSection(active, canConfigure);
  const Component = COMPONENTS[active];
  const { data: workspaces, error: workspaceError, refetch } = useWorkspaces();
  const home = project ? `/control?project=${encodeURIComponent(project)}` : "/control";
  const scopedProject = def.scoped ? project : null;
  const folder = scopedProject ? workspaces?.find((w) => w.path === scopedProject) : undefined;

  usePageHeader(
    <div className="flex min-w-0 items-center gap-1.5 px-1 text-sm">
      <Link href={home} className="flex min-h-10 items-center gap-1 font-semibold hover:text-fg-muted">
        {section && <ChevronLeft className="size-4 @3xl/workspace:hidden" aria-hidden />}
        Control Center
      </Link>
      {section && (
        <>
          <ChevronRight className="hidden size-3.5 shrink-0 text-fg-faint @3xl/workspace:block" aria-hidden />
          <span className="hidden truncate text-fg-muted @3xl/workspace:inline">{def.label}</span>
        </>
      )}
    </div>,
  );

  useEffect(() => {
    document.title = section ? `${def.label} · Control Center` : "Control Center";
  }, [section, def.label]);

  return (
    <div className="flex min-h-0 flex-1">
      <aside className={clsx("min-h-0 w-full flex-col px-3.5 pt-5 @3xl/workspace:flex @3xl/workspace:w-[243px] @3xl/workspace:shrink-0", section ? "hidden" : "flex")}>
        <SectionNav active={active} project={project} canConfigure={canConfigure} />
      </aside>
      <div key={active} className={clsx("min-h-0 min-w-0 flex-1 overflow-y-auto @3xl/workspace:block", !section && "hidden")}>
        <div className="@container/settings mx-auto w-full max-w-[832px] px-4 pb-24 pt-5 @3xl/workspace:px-8 @3xl/workspace:pt-7">
          <div className="min-w-0">
            {!restricted && def.scoped && <ScopeSwitcher project={project} onChange={setProject} />}
            {restricted ? (
              <section className="glass-pane rounded-well border border-edge p-5">
                <h2 className="text-[15px] font-semibold">View only</h2>
                <p className="mt-2 text-[13px] text-fg-muted">Open these controls on your Mac, or allow full control under Devices.</p>
              </section>
            ) : scopedProject && workspaceError && !workspaces ? (
              <ErrorBox title="Couldn’t load this project" error={workspaceError} retry={() => void refetch()} />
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
