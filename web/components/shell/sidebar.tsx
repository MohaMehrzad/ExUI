"use client";

import clsx from "clsx";
import { Archive, ChevronRight, FolderOpen, LayoutGrid, ListChecks, PanelLeftClose, Plus, Search, Settings, SquarePen, TerminalSquare } from "lucide-react";
import Link from "next/link";
import { useRouter, useSearchParams } from "next/navigation";
import { useMemo, useRef, useState } from "react";
import { useArchivedDialog } from "@/components/shell/archived-dialog";
import { SelectionActions, useSidebarSelection } from "@/components/shell/sidebar-selection";
import { IconButton, Kbd, StatusDot } from "@/components/ui";
import { basename, relativeTime, useModKey } from "@/lib/format";
import { useSessionsList, useWorkspaces } from "@/lib/queries";
import { useApp } from "@/lib/store";
import { isApple, useKeyHints } from "@/components/shell/shortcuts";
import { useClientValue } from "@/lib/client-values";
import { COLLAPSED_COUNT, groupSessions, numberedSessions } from "@/lib/sidebar-groups";
import type { SessionItem } from "@/lib/types";

export function Sidebar({ onNavigate, onCollapse }: { onNavigate?(): void; onCollapse?(): void }) {
  const router = useRouter();
  const params = useSearchParams();
  const activeId = params.get("id");
  const { data: sessions, isLoading } = useSessionsList();
  const { data: workspaces } = useWorkspaces();
  const live = useApp((s) => s.live);
  const setPalette = useApp((s) => s.setPalette);
  const connection = useApp((s) => s.connection);
  const modKey = useModKey();
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});
  const [collapsed, setCollapsed] = useState<Record<string, boolean>>({});
  const selection = useSidebarSelection(sessions, live);
  const selectButton = useRef<HTMLButtonElement>(null);

  const { active: liveItems, groups } = useMemo(() => groupSessions(sessions ?? [], workspaces, live), [sessions, workspaces, live]);
  // While ⌃ is held (Mac), the rows ⌃1–9 open show their number.
  const ctrlHeld = useKeyHints((k) => k.ctrl);
  const apple = useClientValue(isApple, false);
  const hints = ctrlHeld && apple;
  const numbers = useMemo(() => new Map(numberedSessions(liveItems, groups).map((x, i) => [x.sessionId, i + 1])), [liveItems, groups]);
  const hint = (id: string) => (hints ? numbers.get(id) : undefined);

  const go = (href: string) => {
    router.push(href);
    onNavigate?.();
  };

  const renderSession = (s: SessionItem, showFolder = false) => (
    <SessionRow
      key={s.sessionId}
      s={s}
      active={s.sessionId === activeId}
      onClick={() => go(`/s?id=${s.sessionId}`)}
      showFolder={showFolder}
      number={hint(s.sessionId)}
      selection={selection.selecting ? selection : undefined}
    />
  );

  return (
    <nav
      aria-label="Sessions"
      className="flex h-full w-full flex-col"
      onKeyDown={(event) => {
        if (event.key === "Escape" && selection.selecting && event.currentTarget.contains(event.target as Node)) {
          event.preventDefault();
          selection.finish();
          requestAnimationFrame(() => selectButton.current?.focus());
        }
      }}
    >
      <div className="flex h-12 shrink-0 items-center gap-1 px-3">
        <Link href="/" className="mr-auto flex items-center gap-2 rounded-md px-1 text-[14px] font-semibold tracking-tight" onClick={onNavigate}>
          <Logo />
          ExUI
        </Link>
        {onCollapse && (
          <IconButton label="Collapse sidebar" size="sm" onClick={onCollapse}>
            <PanelLeftClose className="size-4" />
          </IconButton>
        )}
        <IconButton label="Board: every session by what it needs" size="sm" onClick={() => go("/board")}>
          <LayoutGrid className="size-4" />
        </IconButton>
        <IconButton label="New session" size="sm" onClick={() => go("/")}>
          <SquarePen className="size-4" />
        </IconButton>
      </div>
      <div className="flex shrink-0 items-center gap-1.5 px-3 pb-2">
        {selection.selecting ? (
          <SelectionActions selection={selection} selectButton={selectButton} />
        ) : (
          <>
            <button
              type="button"
              onClick={() => {
                onNavigate?.();
                setPalette(true);
              }}
              className="flex h-8 min-w-0 flex-1 items-center gap-2 rounded-control border border-edge bg-hover px-2.5 text-[13px] text-fg-faint transition-colors hover:border-edge-strong hover:text-fg-muted pointer-coarse:h-11"
            >
              <Search className="size-3.5" aria-hidden />
              <span className="flex-1 text-left">Search</span>
              <Kbd>{modKey}K</Kbd>
            </button>
            {selection.canDiscard && (
              <button
                ref={selectButton}
                type="button"
                aria-label="Select sessions"
                disabled={!sessions?.length}
                onClick={selection.start}
                className="flex h-8 items-center gap-1.5 rounded-control px-2 text-[13px] font-medium text-fg-muted transition-colors hover:bg-hover hover:text-fg active:bg-press disabled:opacity-50 pointer-coarse:h-11"
              >
                <ListChecks className="size-4" aria-hidden /> Select
              </button>
            )}
          </>
        )}
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto px-2 pb-4">
        {liveItems.length > 0 && (
          <Section title="Active">
            {liveItems.map((s) => renderSession(s, true))}
          </Section>
        )}

        {isLoading && !sessions && (
          <div className="space-y-2 px-2 pt-4" aria-hidden>
            {Array.from({ length: 6 }).map((_, i) => (
              <div key={i} className="skeleton h-6" style={{ width: `${60 + ((i * 17) % 35)}%` }} />
            ))}
          </div>
        )}

        {sessions && groups.length === 0 && liveItems.length === 0 && (
          <div className="px-3 py-8 text-center text-[13px] text-fg-muted">
            <FolderOpen className="mx-auto mb-2 size-5 text-fg-faint" aria-hidden />
            Your sessions will appear here.
          </div>
        )}

        {groups.map((g) => {
          const isCollapsed = collapsed[g.cwd] ?? false;
          const showAll = expanded[g.cwd] ?? false;
          const containsActive = g.sessions.some((s) => s.sessionId === activeId);
          const visible = showAll ? g.sessions : g.sessions.slice(0, COLLAPSED_COUNT);
          if (containsActive && !visible.some((s) => s.sessionId === activeId)) {
            const active = g.sessions.find((s) => s.sessionId === activeId);
            if (active) visible.push(active);
          }
          return (
            <div key={g.cwd} className="mt-3">
              <div className="group flex h-7 items-center gap-1 rounded-md pl-1 pr-1 text-[12px] font-medium text-fg-muted">
                <button
                  type="button"
                  className="flex min-w-0 flex-1 items-center gap-1 rounded px-1 py-0.5 text-left hover:text-fg"
                  onClick={() => setCollapsed((c) => ({ ...c, [g.cwd]: !isCollapsed }))}
                  aria-expanded={!isCollapsed}
                  title={g.cwd}
                >
                  <ChevronRight className={clsx("size-3.5 shrink-0 transition-transform duration-150", !isCollapsed && "rotate-90")} aria-hidden />
                  <span className="truncate">{g.name}</span>
                </button>
                {selection.selecting ? (
                  <span className="pr-1 tabular-nums text-accent">
                    {g.sessions.filter((s) => selection.ids?.has(s.sessionId)).length || null}
                  </span>
                ) : (
                  <IconButton
                    label={`New session in ${g.name}`}
                    size="sm"
                    className="size-6 opacity-0 transition-opacity group-hover:opacity-100 focus-visible:opacity-100 max-md:opacity-100"
                    onClick={() => go(`/?cwd=${encodeURIComponent(g.cwd)}`)}
                  >
                    <Plus className="size-3.5" />
                  </IconButton>
                )}
              </div>
              {!isCollapsed && (
                <div className="mt-0.5 space-y-px">
                  {visible.map((s) => renderSession(s))}
                  {g.sessions.length > COLLAPSED_COUNT && (
                    <button
                      type="button"
                      onClick={() => setExpanded((e) => ({ ...e, [g.cwd]: !showAll }))}
                      className="ml-6 rounded px-2 py-1 text-[12px] text-fg-faint hover:text-fg-muted"
                    >
                      {showAll ? "Show less" : `Show ${g.sessions.length - COLLAPSED_COUNT} more`}
                    </button>
                  )}
                </div>
              )}
            </div>
          );
        })}
      </div>

      <div className="flex h-12 shrink-0 items-center gap-1 border-t border-edge px-3">
        <Link
          href="/control"
          onClick={onNavigate}
          className="flex h-8 flex-1 items-center gap-2 rounded-control px-2 text-[13px] text-fg-muted hover:bg-hover hover:text-fg pointer-coarse:h-10"
        >
          <Settings className="size-4" aria-hidden /> Control Center
        </Link>
        <IconButton
          label="Archived sessions"
          size="sm"
          onClick={() => {
            onNavigate?.();
            useArchivedDialog.getState().setOpen(true);
          }}
        >
          <Archive className="size-4" />
        </IconButton>
        <span
          role="status"
          title={connection === "open" ? "Connected" : connection === "connecting" ? "Connecting…" : "Offline — reconnecting"}
          className={clsx("mr-1 size-2 rounded-full", connection === "open" ? "bg-ok" : connection === "connecting" ? "bg-warn" : "bg-danger")}
          aria-label={connection === "open" ? "Connected" : "Reconnecting"}
        />
      </div>
    </nav>
  );
}

function Section({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <div className="mt-1">
      <div className="px-2 pb-1 pt-2 text-xs font-medium text-fg-muted">{title}</div>
      <div className="space-y-px">{children}</div>
    </div>
  );
}

function SessionRow({ s, active, onClick, showFolder, number, selection }: {
  s: SessionItem;
  active: boolean;
  onClick(): void;
  showFolder: boolean;
  number?: number;
  selection?: ReturnType<typeof useSidebarSelection>;
}) {
  const live = useApp((st) => st.live[s.sessionId]);
  const state = live?.state;
  if (selection) {
    const checked = selection.ids?.has(s.sessionId) ?? false;
    const reason = selection.blocked.get(s.sessionId);
    const title = live?.title || s.title || s.sessionId;
    return (
      <label
        className={clsx(
          "flex min-h-8 items-center gap-2 rounded-control px-2 text-[13px] transition-colors pointer-coarse:min-h-11",
          reason ? "cursor-not-allowed text-fg-faint" : checked ? "cursor-pointer bg-accent-soft text-fg" : "cursor-pointer text-fg-muted hover:bg-hover hover:text-fg",
        )}
        title={reason ? `${title} — stop the session before deleting it` : title}
      >
        <input
          type="checkbox"
          className="size-4 shrink-0 cursor-[inherit] accent-accent"
          checked={checked}
          disabled={!!reason}
          onChange={() => selection.toggle(s.sessionId)}
        />
        <span className="min-w-0 flex-1 truncate">{title}</span>
        <span className="shrink-0 text-[11px] tabular-nums text-fg-faint">{reason || relativeTime(s.updatedAt)}</span>
      </label>
    );
  }
  return (
    <button
      type="button"
      onClick={onClick}
      aria-current={active ? "page" : undefined}
      className={clsx(
        "group flex h-8 w-full items-center gap-2 rounded-control pl-6 pr-2 text-left text-[13px] transition-colors pointer-coarse:h-10",
        active ? "bg-press text-fg" : "text-fg-muted hover:bg-hover hover:text-fg",
        showFolder && "pl-2",
      )}
      title={s.title}
    >
      {state ? (
        <StatusDot state={state} />
      ) : s.external ? (
        <TerminalSquare className="size-3.5 shrink-0 text-fg-faint" aria-label="Running in your terminal" />
      ) : null}
      <span className="min-w-0 flex-1 truncate">{live?.title ?? s.title}</span>
      {number ? (
        <Kbd className="shrink-0">⌃{number}</Kbd>
      ) : showFolder ? (
        <span className="max-w-[40%] shrink-0 truncate text-[11px] text-fg-faint">{basename(s.cwd)}</span>
      ) : (
        <span className="shrink-0 text-[11px] tabular-nums text-fg-faint">{relativeTime(s.updatedAt)}</span>
      )}
    </button>
  );
}

export function Logo({ className }: { className?: string }) {
  return (
    <svg viewBox="0 0 24 24" className={clsx("size-5", className)} aria-hidden>
      <rect x="1.5" y="1.5" width="21" height="21" rx="6.5" className="fill-fg" />
      <path d="M8 9.2 11.2 12 8 14.8M12.6 15.2h3.6" className="stroke-field" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" fill="none" />
    </svg>
  );
}
