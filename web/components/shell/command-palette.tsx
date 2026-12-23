"use client";

import { Command } from "cmdk";
import { Dialog } from "radix-ui";
import { Archive, FolderOpen, Keyboard, LayoutGrid, Monitor, MessageSquare, Moon, Plus, Settings, Sun } from "lucide-react";
import { useRouter } from "next/navigation";
import clsx from "clsx";
import { useDeferredValue, useState } from "react";
import { useShortcut, useShortcutSheet } from "@/components/shell/shortcuts";
import { SearchSnippet } from "@/components/search-snippet";
import { useArchivedDialog } from "@/components/shell/archived-dialog";
import { StatusDot } from "@/components/ui";
import { controlHref } from "@/features/control/nav";
import { SECTIONS } from "@/features/control/registry";
import { basename, relativeTime } from "@/lib/format";
import { useSessionsList, useWorkspaces } from "@/lib/queries";
import { useApp } from "@/lib/store";
import { setTheme } from "@/lib/theme";
import { useWaiting, useWaitingTitle } from "@/lib/waiting";

export function CommandPalette() {
  const open = useApp((s) => s.paletteOpen);
  const setOpen = useApp((s) => s.setPalette);

  useShortcut("palette", () => setOpen(!useApp.getState().paletteOpen));

  return (
    <Dialog.Root open={open} onOpenChange={setOpen}>
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-40 bg-(--scrim)" />
        <Dialog.Content className="glass-float fixed left-1/2 top-(--dialog-top) z-50 w-[calc(100vw-24px)] max-w-xl -translate-x-1/2 overflow-hidden rounded-pane border border-edge outline-none animate-in short:top-2">
          <Dialog.Title className="sr-only">Command palette</Dialog.Title>
          <Dialog.Description className="sr-only">Search sessions, folders and actions</Dialog.Description>
          <PaletteBody close={() => setOpen(false)} />
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/** Mounted only while open, so the query starts empty every time. */
function PaletteBody({ close }: { close(): void }) {
  const [query, setQuery] = useState("");
  const deferred = useDeferredValue(query);
  const { data: sessions } = useSessionsList(deferred.trim() || undefined);
  const { data: workspaces } = useWorkspaces();
  const live = useApp((s) => s.live);
  const waiting = useWaiting();
  const titleOf = useWaitingTitle();
  const router = useRouter();
  const folders = (workspaces ?? [])
    .filter((w) => w.exists && (!query || `${w.name} ${w.path}`.toLowerCase().includes(query.toLowerCase())))
    .slice(0, query ? 20 : 6);
  const run = (fn: () => void) => {
    close();
    fn();
  };
  return (
          <Command label="Command palette" shouldFilter={false} className="flex max-h-[min(60dvh,40rem)] flex-col short:max-h-[calc(100dvh-1rem)]">
            <Command.Input
              value={query}
              onValueChange={setQuery}
              placeholder="Search sessions (and what was said in them), folders, actions…"
              className="h-12 shrink-0 border-b border-edge bg-transparent px-4 text-[15px] outline-none placeholder:text-fg-faint"
            />
            <Command.List className="min-h-0 flex-1 overflow-y-auto p-1.5 [&_[cmdk-group-heading]]:px-2 [&_[cmdk-group-heading]]:pb-1 [&_[cmdk-group-heading]]:pt-2.5 [&_[cmdk-group-heading]]:text-xs [&_[cmdk-group-heading]]:font-medium [&_[cmdk-group-heading]]:text-fg-muted">
              <Command.Empty className="px-3 py-8 text-center text-[13px] text-fg-muted">Nothing found.</Command.Empty>
              {!query && waiting.length > 0 && (
                <Command.Group heading="Waiting for you">
                  {waiting.map((w) => (
                    <Item key={w.sessionId} value={`waiting:${w.sessionId}`} icon={<StatusDot state={w.state} />} hint={basename(w.cwd)} onSelect={() => run(() => router.push(`/s?id=${w.sessionId}`))}>
                      {titleOf(w)}
                    </Item>
                  ))}
                </Command.Group>
              )}
              {!query && (
                <Command.Group heading="Actions">
                  <Item icon={<Plus />} onSelect={() => run(() => router.push("/"))}>
                    New session
                  </Item>
                  <Item icon={<LayoutGrid />} onSelect={() => run(() => router.push("/board"))}>
                    Board
                  </Item>
                  <Item icon={<Settings />} onSelect={() => run(() => router.push("/control"))}>
                    Control Center
                  </Item>
                  <Item icon={<Sun />} onSelect={() => run(() => setTheme("light"))}>
                    Light theme
                  </Item>
                  <Item icon={<Moon />} onSelect={() => run(() => setTheme("dark"))}>
                    Dark theme
                  </Item>
                  <Item icon={<Monitor />} onSelect={() => run(() => setTheme("system"))}>
                    System theme
                  </Item>
                  <Item icon={<Keyboard />} onSelect={() => run(() => useShortcutSheet.getState().setOpen(true))}>
                    Keyboard shortcuts
                  </Item>
                  <Item icon={<Archive />} onSelect={() => run(() => useArchivedDialog.getState().setOpen(true))}>
                    Archived sessions
                  </Item>
                </Command.Group>
              )}
              <ControlItems query={deferred} run={(href) => run(() => router.push(href))} />
              {(sessions?.length ?? 0) > 0 && (
                <Command.Group heading="Sessions">
                  {sessions!.slice(0, 30).map((s) => (
                    <Item
                      key={s.sessionId}
                      value={s.sessionId}
                      icon={live[s.sessionId] ? <StatusDot state={live[s.sessionId]!.state} /> : <MessageSquare />}
                      onSelect={() => run(() => router.push(`/s?id=${s.sessionId}`))}
                      hint={basename(s.cwd)}
                      meta={relativeTime(s.updatedAt)}
                      detail={s.snippet ? <SearchSnippet text={s.snippet} /> : undefined}
                    >
                      {s.title}
                    </Item>
                  ))}
                </Command.Group>
              )}
              {folders.length > 0 && (
                <Command.Group heading="Start in folder">
                  {folders.map((w) => (
                    <Item key={w.path} value={`ws:${w.path}`} icon={<FolderOpen />} hint={w.displayPath} onSelect={() => run(() => router.push(`/?cwd=${encodeURIComponent(w.path)}`))}>
                      {w.name}
                    </Item>
                  ))}
                </Command.Group>
              )}
            </Command.List>
          </Command>
  );
}

function Item({
  children,
  icon,
  hint,
  meta,
  onSelect,
  value,
  detail,
}: {
  children: React.ReactNode;
  /** A second line (where a search matched inside the conversation). */
  detail?: React.ReactNode;
  icon: React.ReactNode;
  /** Where it is (a folder, a description). */
  hint?: string;
  /** When, right-aligned in tabular figures. */
  meta?: string;
  onSelect(): void;
  value?: string;
}) {
  return (
    <Command.Item
      value={value ?? String(children)}
      onSelect={onSelect}
      className={clsx(
        "flex cursor-default items-center gap-2.5 rounded-control px-2 text-[13.5px] text-fg data-[selected=true]:bg-hover",
        detail ? "py-1.5" : "h-9 pointer-coarse:h-11",
      )}
    >
      <span className={clsx("flex size-4 shrink-0 justify-center text-fg-muted [&>svg]:size-4", detail ? "self-start pt-0.5" : "items-center")}>{icon}</span>
      <span className="min-w-0 flex-1">
        <span className="block truncate">{children}</span>
        {detail && <span className="mt-0.5 line-clamp-2 block text-[12px] leading-snug text-fg-muted">{detail}</span>}
      </span>
      {hint && <span className="max-w-[40%] shrink-0 truncate text-xs text-fg-faint">{hint}</span>}
      {meta && <span className="w-14 shrink-0 text-right text-xs tabular-nums text-fg-faint">{meta}</span>}
    </Command.Item>
  );
}

/** Control Center pages, matched by name, description and keywords. */
function ControlItems({ query, run }: { query: string; run(href: string): void }) {
  const q = query.trim().toLowerCase();
  if (!q) return null;
  const words = q.split(/\s+/);
  const matches = SECTIONS.filter((s) => {
    const hay = `${s.label} ${s.blurb} ${s.keywords ?? ""} ${s.id}`.toLowerCase();
    return words.every((w) => hay.includes(w));
  }).slice(0, 6);
  if (!matches.length) return null;
  return (
    <Command.Group heading="Control Center">
      {matches.map((s) => (
        <Item key={s.id} value={`control-${s.id}`} icon={<s.icon />} onSelect={() => run(controlHref(s.id))} hint={s.blurb}>
          {s.label}
        </Item>
      ))}
    </Command.Group>
  );
}
