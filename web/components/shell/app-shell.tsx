"use client";

import { Dialog } from "radix-ui";
import { Eye, Menu as MenuIcon, RefreshCw, WifiOff, X } from "lucide-react";
import { useRouter } from "next/navigation";
import { Suspense, useEffect, useMemo, useRef, useState } from "react";
import { ArchivedDialog } from "@/components/shell/archived-dialog";
import { CommandPalette } from "@/components/shell/command-palette";
import { WaitingChip } from "@/components/shell/waiting-chip";
import { UsageBar } from "@/components/shell/usage-bar";
import { DeviceRequests } from "@/components/shell/device-requests";
import { Sidebar } from "@/components/shell/sidebar";
import { SidebarRail } from "@/components/shell/sidebar-rail";
import { ShortcutListener, ShortcutSheet, useShortcut } from "@/components/shell/shortcuts";
import { Toaster } from "@/components/toaster";
import { Button, IconButton, Spinner } from "@/components/ui";
import { useLayout, useShapeLayout } from "@/lib/layout";
import { useMe, useSessionsList, useWorkspaces } from "@/lib/queries";
import { groupSessions, numberedSessions } from "@/lib/sidebar-groups";
import { useScreenShape } from "@/lib/screen";
import { useApp } from "@/lib/store";
import { useWaiting } from "@/lib/waiting";
import { socket } from "@/lib/ws";

/**
 * Authenticated app frame. Wide and tall screens: a glass sidebar (full, or a narrow rail with ⌘B)
 * beside the workspace. Short screens (a phone on its side): always the rail. Phones: a drawer.
 * The workspace holds the header bar, status banners and the page's one <main>; it is a size
 * container (`@container/workspace`) so pages lay out by the room they actually have.
 */
export function AppShell({ children, header }: { children: React.ReactNode; header?: React.ReactNode }) {
  const { data: me, isLoading, error: meError, refetch: refetchMe, isFetching: fetchingMe } = useMe();
  const setMe = useApp((s) => s.setMe);
  const shape = useScreenShape();
  const hydrate = useLayout((s) => s.hydrate);
  const [layout, setLayout] = useShapeLayout(shape);
  const [drawerOpen, setDrawerOpen] = useState(false);
  const waitingCount = useWaiting().length;
  const usesDrawer = shape === "phone" || shape === "short";
  const rail = shape === "short" || (shape !== "phone" && layout.sidebar === "rail");

  useEffect(() => hydrate(), [hydrate]);

  useEffect(() => {
    if (!me) return;
    setMe(me);
    // Only signed-in pages open the event socket (the login page has no credentials yet).
    socket.start();
  }, [me, setMe]);

  // ⌘B: the full sidebar ↔ rail on desktops, the drawer on phones and short screens.
  useShortcut("sidebar", () => {
    if (usesDrawer) setDrawerOpen((o) => !o);
    else setLayout({ sidebar: useLayout.getState().shapes[shape].sidebar === "rail" ? "full" : "rail" });
  });

  // ⌃1–9: the sessions in the order the sidebar lists them.
  const router = useRouter();
  const { data: sessions } = useSessionsList();
  const { data: workspaces } = useWorkspaces();
  const live = useApp((s) => s.live);
  const numbered = useMemo(() => {
    const { active, groups } = groupSessions(sessions ?? [], workspaces, live);
    return numberedSessions(active, groups);
  }, [sessions, workspaces, live]);
  useShortcut("session.number", (n) => {
    const s = numbered[n];
    if (s) router.push(`/s?id=${s.sessionId}`);
  });

  // Rotating or resizing into another shape closes the drawer (state adjusted during render).
  const [drawerShape, setDrawerShape] = useState(shape);
  if (drawerShape !== shape) {
    setDrawerShape(shape);
    setDrawerOpen(false);
  }

  if (!me && meError && !isLoading) return <Unreachable retrying={fetchingMe} onRetry={() => void refetchMe()} />;
  if (isLoading || !me) {
    return (
      <div className="flex h-dvh items-center justify-center">
        <Spinner />
      </div>
    );
  }

  return (
    <div className="flex h-dvh overflow-hidden">
      {shape !== "phone" &&
        (rail ? (
          <SidebarRail
            expandLabel={usesDrawer ? "Open sessions" : "Show sidebar"}
            onExpand={() => (usesDrawer ? setDrawerOpen(true) : setLayout({ sidebar: "full" }))}
          />
        ) : (
          <aside className="glass-pane w-[272px] shrink-0 border-r border-edge">
            <Suspense>
              <Sidebar onCollapse={() => setLayout({ sidebar: "rail" })} />
            </Suspense>
          </aside>
        ))}

      <Dialog.Root open={drawerOpen && usesDrawer} onOpenChange={setDrawerOpen}>
        <Dialog.Portal>
          <Dialog.Overlay className="fixed inset-0 z-40 bg-(--scrim)" />
          <Dialog.Content
            aria-describedby={undefined}
            className="glass-float fixed inset-y-0 left-0 z-40 w-[min(86vw,320px)] border-r border-edge outline-none animate-drawer"
          >
            <Dialog.Title className="sr-only">Sessions</Dialog.Title>
            <Suspense>
              <Sidebar onNavigate={() => setDrawerOpen(false)} />
            </Suspense>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>

      <div className="@container/workspace relative flex min-w-0 flex-1 flex-col">
        <UsageBar />
        {(header || shape === "phone" || waitingCount > 0) && <div className="glass-pane flex h-12 shrink-0 items-center gap-1 border-b border-edge px-2 short:h-10 md:px-3">
          {shape === "phone" && (
            <span className="relative">
              <IconButton label={waitingCount ? `Open sessions (${waitingCount} waiting for you)` : "Open sessions"} onClick={() => setDrawerOpen(true)}>
                <MenuIcon className="size-[18px]" />
              </IconButton>
              {waitingCount > 0 && <span className="pointer-events-none absolute right-1.5 top-1.5 size-2 rounded-full bg-warn ring-2 ring-(--raised-solid)" aria-hidden />}
            </span>
          )}
          <div className="flex min-w-0 flex-1 items-center">{header}</div>
          <Suspense>
            <WaitingChip />
          </Suspense>
        </div>}
        <StatusBanners />
        <main className="relative flex min-h-0 min-w-0 flex-1 flex-col">{children}</main>
      </div>
      <CommandPalette />
      <ArchivedDialog />
      <ShortcutListener />
      <ShortcutSheet />
      <DeviceRequests />
      <Toaster />
    </div>
  );
}

function StatusBanners() {
  const connection = useApp((s) => s.connection);
  const loaded = useApp((s) => s.loadedBuildId);
  const server = useApp((s) => s.serverBuildId);
  const viewOnly = useApp((s) => s.me?.viewOnly ?? false);
  const [viewOnlyDismissed, setViewOnlyDismissed] = useState(false);
  // Only mention a disconnect that lasts a few seconds (reconnects are usually instant).
  const [late, setLate] = useState(false);
  useEffect(() => {
    if (connection === "open") return;
    const t = setTimeout(() => setLate(true), 2500);
    return () => {
      clearTimeout(t);
      setLate(false);
    };
  }, [connection]);
  const showOffline = late && connection !== "open";
  return (
    <>
      {showOffline && (
        <div role="status" className="mx-3 mt-2 flex items-center gap-2 rounded-control bg-warn-soft px-3 py-2 text-[13px] text-fg">
          <WifiOff className="size-4 text-warn" aria-hidden />
          Reconnecting to ExUI… Codex keeps working in the background.
        </div>
      )}
      {viewOnly && !viewOnlyDismissed && (
        <div role="status" className="mx-3 mt-2 flex items-center gap-2 rounded-control bg-hover px-3 py-2 text-[13px] text-fg-muted">
          <Eye className="size-4 shrink-0" aria-hidden />
          <span className="min-w-0 flex-1">View only: this device can watch and stop Codex, but not start, send or approve anything. Your Mac can give it full control in Control Center → Devices.</span>
          <IconButton label="Dismiss" size="sm" onClick={() => setViewOnlyDismissed(true)}>
            <X className="size-3.5" />
          </IconButton>
        </div>
      )}
      {loaded && server && loaded !== server && (
        <div role="status" className="mx-3 mt-2 flex items-center gap-2 rounded-control bg-accent-soft px-3 py-2 text-[13px]">
          <RefreshCw className="size-4 text-accent" aria-hidden />
          <span className="flex-1">ExUI was updated.</span>
          <Button size="sm" variant="secondary" onClick={() => location.reload()}>
            Reload
          </Button>
        </div>
      )}
    </>
  );
}

/** How often to try again on our own while the server can't be reached. */
const UNREACHABLE_RETRY_MS = 5000;

/** The page loaded but the server doesn't answer (the Mac is asleep, ExUI stopped, no network). */
function Unreachable({ retrying, onRetry }: { retrying: boolean; onRetry(): void }) {
  const retry = useRef(onRetry);
  useEffect(() => {
    retry.current = onRetry;
  });
  useEffect(() => {
    const tryAgain = () => retry.current();
    const t = setInterval(tryAgain, UNREACHABLE_RETRY_MS);
    window.addEventListener("online", tryAgain);
    return () => {
      clearInterval(t);
      window.removeEventListener("online", tryAgain);
    };
  }, []);
  return (
    <main className="flex h-dvh flex-col items-center justify-center gap-3 px-6 text-center">
      <WifiOff className="size-6 text-fg-faint" aria-hidden />
      <p className="text-[15px] font-medium">Can&apos;t reach ExUI on your Mac</p>
      <p className="max-w-sm text-[13px] text-fg-muted">
        It may be asleep, or ExUI isn&apos;t running (<code className="font-mono text-[12px]">exui open</code> starts it). This page keeps trying.
      </p>
      <Button onClick={onRetry} loading={retrying}>
        <RefreshCw className="size-3.5" aria-hidden /> Try now
      </Button>
    </main>
  );
}
