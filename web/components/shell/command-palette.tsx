"use client";

import { restoreDialogFocus } from "@/lib/dialog-focus";

import { Command } from "cmdk";
import { Dialog } from "radix-ui";
import { Archive, FolderOpen, Keyboard, LayoutGrid, Monitor, MessageSquare, Moon, Plus, Search, Settings, Sun, X } from "lucide-react";
import { usePathname, useRouter, useSearchParams } from "next/navigation";
import clsx from "clsx";
import { useDeferredValue, useState } from "react";
import { useShortcut, useShortcutSheet } from "@/components/shell/shortcuts";
import { SearchSnippet } from "@/components/search-snippet";
import { useArchivedDialog } from "@/components/shell/archived-dialog";
import { IconButton, StatusDot } from "@/components/ui";
import { PopupGlass } from "@/components/glass";
import { controlHref } from "@/features/control/nav";
import { matchingSections } from "@/features/control/registry";
import { basename, relativeTime } from "@/lib/format";
import { useSessionsList, useWorkspaces } from "@/lib/queries";
import { useApp, useCan } from "@/lib/store";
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
        <Dialog.Content onCloseAutoFocus={restoreDialogFocus} className="glass-float glass-sheet fixed left-1/2 top-(--dialog-top) z-50 w-[calc(100vw-24px)] max-w-xl -translate-x-1/2 overflow-hidden rounded-pane border border-edge outline-none animate-in">
          <PopupGlass />
          <Dialog.Title className="sr-only">Command palette</Dialog.Title>
          <Dialog.Description className="sr-only">Search sessions, folders, settings and actions</Dialog.Description>
          <PaletteBody close={() => setOpen(false)} />
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/** Mounted only while open, so the query starts empty every time. */
function PaletteBody({ close }: { close(): void }) {
  const [query, setQuery] = useState("");
  const term = query.trim();
  const deferred = useDeferredValue(term);
  const results = useSessionsList(deferred || undefined);
  const canChat = useCan("chat");
  const foldersQuery = useWorkspaces();
  const { data: workspaces } = foldersQuery;
  // A deferred response can still be selectable by Enter. Never show the last query's results.
  const stale = term !== deferred || results.isPlaceholderData;
  const sessions = stale ? undefined : results.data;
  const failed = results.isError || results.isPaused || (canChat && (foldersQuery.isError || foldersQuery.isPaused));
  const loading = !failed && (stale || results.isPending || (canChat && foldersQuery.isPending));
  const live = useApp((s) => s.live);
  const waiting = useWaiting();
  const titleOf = useWaitingTitle();
  const router = useRouter();
  const folders = (workspaces ?? [])
    .filter((w) => w.exists && (!term || `${w.name} ${w.path} ${w.displayPath}`.toLowerCase().includes(term.toLowerCase())))
    .slice(0, term ? 20 : 6);
  const actions = [
    ...(canChat ? [{ title: "New session", keywords: "start chat create", Icon: Plus, select: () => router.push("/") }] : []),
    { title: "Board", keywords: "all sessions", Icon: LayoutGrid, select: () => router.push("/board") },
    { title: "Control Center", keywords: "settings preferences", Icon: Settings, select: () => router.push("/control") },
    { title: "Light theme", keywords: "appearance", Icon: Sun, select: () => setTheme("light") },
    { title: "Dark theme", keywords: "appearance", Icon: Moon, select: () => setTheme("dark") },
    { title: "System theme", keywords: "appearance automatic", Icon: Monitor, select: () => setTheme("system") },
    { title: "Keyboard shortcuts", keywords: "hotkeys keys", Icon: Keyboard, select: () => useShortcutSheet.getState().setOpen(true) },
    { title: "Archived sessions", keywords: canChat ? "restore unarchive" : "", Icon: Archive, select: () => useArchivedDialog.getState().setOpen(true) },
  ].filter(({ title, keywords }) => query.trim().toLowerCase().split(/\s+/).every((word) => (title + " " + keywords).toLowerCase().includes(word)));
  const run = (fn: () => void) => {
    close();
    fn();
  };
  return (
    <Command label="Command palette" shouldFilter={false} className="flex max-h-[min(60dvh,40rem,var(--dialog-max-h))] flex-col short:max-h-(--dialog-max-h)">
      <div className="flex min-h-14 shrink-0 items-center gap-2.5 border-b border-edge pl-4 pr-2 focus-within:border-accent">
        <Search className="size-[18px] shrink-0 text-fg-muted" aria-hidden />
        <Command.Input
          value={query}
          onValueChange={setQuery}
          placeholder="Search sessions…"
          className="h-12 min-w-0 flex-1 bg-transparent text-[.94rem] outline-none placeholder:text-fg-faint pointer-coarse:text-base"
        />
        <Dialog.Close asChild>
          <IconButton label="Close search" size="sm" onKeyDown={(e) => { if (e.key === "Enter") e.stopPropagation(); }}><X className="size-4" aria-hidden /></IconButton>
        </Dialog.Close>
      </div>
      {failed && (
        <div role="alert" className="flex flex-wrap items-center justify-between gap-1 px-4 pt-3 text-[.82rem] text-fg-muted">
          <span>Some results couldn’t load.</span>
          <button type="button" className="min-h-9 px-2 font-semibold text-accent" onKeyDown={(e) => { if (e.key === "Enter") e.stopPropagation(); }} onClick={() => {
            void results.refetch();
            void foldersQuery.refetch();
          }}>Retry</button>
        </div>
      )}
      <Command.List className="min-h-0 flex-1 overflow-y-auto p-1.5 [&_[cmdk-group-heading]]:px-2 [&_[cmdk-group-heading]]:pb-1 [&_[cmdk-group-heading]]:pt-2.5 [&_[cmdk-group-heading]]:text-xs [&_[cmdk-group-heading]]:font-medium [&_[cmdk-group-heading]]:text-fg-muted">
        {loading ? (
          <Command.Loading className="px-3 py-2 text-xs text-fg-muted">Searching…</Command.Loading>
        ) : !failed && (
          <Command.Empty className="px-3 py-8 text-center text-sm text-fg-muted">No matches. Try a folder name or a word from a message.</Command.Empty>
        )}
        {!term && waiting.length > 0 && (
          <Command.Group heading="Waiting for you">
            {waiting.map((w) => (
              <Item key={w.sessionId} value={`waiting:${w.sessionId}`} icon={<StatusDot state={w.state} />} hint={basename(w.cwd)} onSelect={() => run(() => router.push(`/s?id=${w.sessionId}`))}>
                {titleOf(w)}
              </Item>
            ))}
          </Command.Group>
        )}
        {actions.length > 0 && (
          <Command.Group heading="Actions">
            {actions.map(({ title, Icon, select }) => (
              <Item key={title} value={`action:${title}`} icon={<Icon />} onSelect={() => run(select)}>{title}</Item>
            ))}
          </Command.Group>
        )}
        <ControlItems query={term} run={(href) => run(() => router.push(href))} />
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
        {canChat && folders.length > 0 && (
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
        "flex min-h-10 cursor-pointer items-center gap-2.5 rounded-control px-2 text-[.86rem] text-fg data-[selected=true]:bg-hover pointer-coarse:min-h-11",
        detail && "py-1.5",
      )}
    >
      <span className={clsx("flex size-4 shrink-0 justify-center text-fg-muted [&>svg]:size-4", detail ? "self-start pt-0.5" : "items-center")}>{icon}</span>
      <span className="min-w-0 flex-1">
        <span className="block truncate">{children}</span>
        {detail && <span className="mt-0.5 line-clamp-2 block text-[12px] leading-snug text-fg-muted">{detail}</span>}
      </span>
      {hint && <span className="max-w-[36%] truncate text-xs text-fg-faint">{hint}</span>}
      {meta && <span className="shrink-0 text-right text-xs tabular-nums text-fg-faint max-sm:hidden">{meta}</span>}
    </Command.Item>
  );
}

/** Control Center pages, matched by name, description and keywords. */
function ControlItems({ query, run }: { query: string; run(href: string): void }) {
  const path = usePathname();
  const params = useSearchParams();
  const project = path === "/control" ? params.get("project") : null;
  const canConfigure = useCan("configure");
  if (!query) return null;
  const matches = matchingSections(query, canConfigure).flatMap((group) => group.items).slice(0, 6);
  if (!matches.length) return null;
  return (
    <Command.Group heading="Control Center">
      {matches.map((s) => (
        <Item key={s.id} value={`control-${s.id}`} icon={<s.icon />} onSelect={() => run(controlHref(s.id, project))} hint={s.blurb}>
          {s.label}
        </Item>
      ))}
    </Command.Group>
  );
}
