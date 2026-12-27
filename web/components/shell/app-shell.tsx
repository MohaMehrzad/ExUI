"use client";

import { restoreDialogFocus } from "@/lib/dialog-focus";

import { Dialog } from "radix-ui";
import { Eye, Menu as MenuIcon, RefreshCw, WifiOff, X } from "lucide-react";
import { usePathname, useRouter } from "next/navigation";
import { Suspense, useEffect, useMemo, useRef, useState } from "react";
import { ArchivedDialog } from "@/components/shell/archived-dialog";
import { CommandPalette } from "@/components/shell/command-palette";
import { WaitingChip } from "@/components/shell/waiting-chip";
import { AccessPanel } from "@/components/access-panel";
import { GettingStarted } from "@/components/shell/getting-started";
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
import { useCompactSidebar, useScreenShape } from "@/lib/screen";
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
  const hasPolicy = useApp((s) => s.me !== null);
  const setMe = useApp((s) => s.setMe);
  const shape = useScreenShape();
  const hydrate = useLayout((s) => s.hydrate);
  const [layout, setLayout] = useShapeLayout(shape);
  const [drawerOpen, setDrawerOpen] = useState(false);
  const [guideOpen, setGuideOpen] = useState(false);
  const openGuide = () => setGuideOpen(true);
  const waitingCount = useWaiting().length;
  const narrow = useCompactSidebar();
  const usesDrawer = shape === "phone" || shape === "short" || narrow;
  const rail = usesDrawer || layout.sidebar === "rail";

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
  const [drawerShape, setDrawerShape] = useState(usesDrawer ? shape : null);
  if (drawerShape !== (usesDrawer ? shape : null)) {
    setDrawerShape(usesDrawer ? shape : null);
    setDrawerOpen(false);
  }

  if (!me && meError && !isLoading) return <Unreachable retrying={fetchingMe} onRetry={() => void refetchMe()} />;
  if (isLoading || !me || !hasPolicy) {
    return (
      <div className="flex h-dvh items-center justify-center">
        <Spinner />
      </div>
    );
  }

  const drawerButton = shape === "phone" && (
    <span className="relative">
      <IconButton label={waitingCount ? `Open sessions (${waitingCount} waiting for you)` : "Open sessions"} onClick={() => setDrawerOpen(true)}>
        <MenuIcon className="size-[19px]" />
      </IconButton>
      {waitingCount > 0 && <span className="pointer-events-none absolute right-1.5 top-1.5 size-2 rounded-full bg-warn ring-2 ring-(--raised-solid)" aria-hidden />}
    </span>
  );
  const hasHeader = !!header || waitingCount > 0;
  return (
    <div data-glass-scene="" className="relative isolate top-(--view-offset) flex h-(--view-height) overflow-hidden">
      {/* Only the empty, shared field is an optical input. Never rasterize app content. */}
      <div aria-hidden="true" data-glass-art="" className="glass-grid" />
      {shape !== "phone" &&
        (rail ? (
          <SidebarRail
            onGuide={openGuide}
            expandLabel={usesDrawer ? "Open sessions" : "Show sidebar"}
            onExpand={() => (usesDrawer ? setDrawerOpen(true) : setLayout({ sidebar: "full" }))}
          />
        ) : (
          <aside data-glass-skip="" className="floating-sidebar my-2.5 ml-2.5 w-[262px] shrink-0 rounded-sheet">
            <Suspense>
              <Sidebar onGuide={openGuide} onCollapse={() => setLayout({ sidebar: "rail" })} />
            </Suspense>
          </aside>
        ))}

      <Dialog.Root open={drawerOpen && usesDrawer} onOpenChange={setDrawerOpen}>
        <Dialog.Portal>
          <Dialog.Overlay className="fixed inset-0 z-40 bg-(--scrim)" />
          <Dialog.Content onCloseAutoFocus={restoreDialogFocus}
            aria-describedby={undefined}
            className="glass-float glass-sheet session-drawer fixed z-40 w-[min(91vw,320px)] rounded-sheet outline-none animate-drawer"
          >
            <Dialog.Title className="sr-only">Sessions</Dialog.Title>
            <Suspense>
              <Sidebar onGuide={openGuide} onNavigate={() => setDrawerOpen(false)} />
            </Suspense>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>

      <div data-glass-skip="" className="@container/workspace relative flex min-w-0 flex-1 flex-col">
        <div className="workspace-bar">
          <UsageBar start={!hasHeader && drawerButton} />
          {hasHeader && <div className="app-header flex min-h-12 items-center gap-1 px-2 short:min-h-10 md:px-4">
            {drawerButton}
            <div className="header-content flex min-w-0 flex-1 items-center">{header}</div>
            <Suspense>
              <WaitingChip />
            </Suspense>
          </div>}
        </div>
        <StatusBanners />
        <main className="relative flex min-h-0 min-w-0 flex-1 flex-col">{children}</main>
      </div>
      <GettingStarted open={guideOpen} onOpenChange={setGuideOpen} />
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
  const path = usePathname();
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
      {viewOnly && path !== "/s" && !viewOnlyDismissed && (
        <div role="status" className="mx-3 mt-2 flex items-center gap-2 rounded-control bg-hover px-3 py-2 text-[13px] text-fg-muted">
          <Eye className="size-4 shrink-0" aria-hidden />
          <span className="min-w-0 flex-1">View only. You can follow sessions, stop work or deny requests. Change access on your Mac in Control Center → Devices.</span>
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
    <AccessPanel>
      <WifiOff className="mb-4 size-6 text-fg-muted" aria-hidden />
      <h1 className="text-2xl font-semibold tracking-[-.04em]">Can&apos;t reach ExUI on your Mac</h1>
      <p className="mt-2 text-sm leading-relaxed text-fg-muted">
        Make sure your Mac is awake, open the ExUI app and check your connection. This page will reconnect automatically.
      </p>
      <Button className="mt-5" variant="primary" onClick={onRetry} loading={retrying}>
        {!retrying && <RefreshCw className="size-4" aria-hidden />} Try now
      </Button>
    </AccessPanel>
  );
}
