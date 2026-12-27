"use client";

import { QueryClient, QueryClientProvider, useQueryClient } from "@tanstack/react-query";
import { Tooltip } from "radix-ui";
import { useRouter } from "next/navigation";
import { useEffect, useRef, useState } from "react";
import { GlassProvider } from "@/components/glass";
import { trackDialogOpeners } from "@/lib/dialog-focus";
import { followVisualViewport } from "@/lib/visual-viewport";
import { followDisplayPrefsFromOtherTabs } from "@/lib/display-prefs";
import { PUSH_KEY, pushState, pushSupport } from "@/lib/push";
import { useApp } from "@/lib/store";
import { refreshHealth } from "@/lib/queries";
import type { JobInfo, LiveStatus } from "@/lib/types";
import type { UsageReply } from "@/lib/control/queries";
import { latestUsage, usageKey } from "@/lib/usage";
import { socket, type Hello } from "@/lib/ws";

export const NOTIFY_KEY = "exui-notify";

function notificationsEnabled(): boolean {
  try {
    return localStorage.getItem(NOTIFY_KEY) === "1" && typeof Notification !== "undefined" && Notification.permission === "granted";
  } catch {
    return false;
  }
}

function pushEnabled(): boolean {
  try {
    return localStorage.getItem(PUSH_KEY) === "1";
  } catch {
    return false;
  }
}

/** Global wiring: socket status, live sessions, index changes, desktop notifications. */
function Wiring() {
  const qc = useQueryClient();
  const router = useRouter();
  const prev = useRef<Record<string, LiveStatus["state"]>>({});
  useEffect(() => {
    const app = useApp.getState();
    let invalidate: ReturnType<typeof setTimeout> | null = null;
    const onStatus = (status: typeof socket.status) => {
      app.setConnection(status);
      if (status === "closed") void qc.invalidateQueries({ queryKey: ["me"] });
    };
    let connected = false;
    const onHello = (h: Hello) => {
      if (connected) void refreshHealth(qc);
      connected = true;
      app.replaceLive(h.live);
      prev.current = Object.fromEntries(h.live.map((s) => [s.sessionId, s.state]));
      onChanged();
      app.setServerBuild(h.buildId);
      if (pushSupport() === "ok") {
        void qc.fetchQuery({ queryKey: ["push"], queryFn: pushState, staleTime: 0 }).catch(() => {});
      }
      if (qc.getQueryData(usageKey)) void qc.invalidateQueries({ queryKey: usageKey }, { cancelRefetch: false });
    };
    const onUsage = (usage: UsageReply) => {
      qc.setQueryData<UsageReply>(usageKey, (old) => latestUsage(old, usage));
    };
    const onLive = (s: LiveStatus) => {
      app.setLive(s);
      if (s.state === "exited") onChanged();
      const before = prev.current[s.sessionId];
      prev.current[s.sessionId] = s.state;
      // Push (when on) covers this device; a second, in-page notification would only repeat it.
      if (before === s.state || !document.hidden || !notificationsEnabled() || pushEnabled()) return;
      const title = s.title ?? "Codex";
      const heading =
        s.state === "awaiting_input" ? "Codex needs your input" : s.state === "idle" && (before === "running" || before === "awaiting_input") ? "Codex finished" : null;
      if (!heading) return;
      const n = new Notification(heading, { body: title, tag: s.sessionId });
      // Clicking it brings this window forward on that session.
      n.onclick = () => {
        window.focus();
        router.push(`/s?id=${s.sessionId}`);
        n.close();
      };
    };
    const onChanged = () => {
      if (invalidate) clearTimeout(invalidate);
      invalidate = setTimeout(() => {
        qc.invalidateQueries({ queryKey: ["sessions"] });
        qc.invalidateQueries({ queryKey: ["session"] });
        qc.invalidateQueries({ queryKey: ["workspaces"] });
      }, 600);
    };
    // The Mac changed the remote policy: refresh what this device may do.
    const onConfig = (topic: string) => {
      if (topic === "policy" || topic === "all") void qc.invalidateQueries({ queryKey: ["me"] });
      if (topic === "account" || topic === "environment" || topic === "all") void refreshHealth(qc);
      if (topic === "account") {
        void qc.resetQueries({ queryKey: usageKey });
        void qc.resetQueries({ queryKey: ["control", "account"] });
      }
    };
    const onJob = (job: JobInfo) => {
      if (job.kind === "cli-update" && job.status !== "running") void refreshHealth(qc);
    };
    socket.jobListeners.add(onJob);
    socket.statusListeners.add(onStatus);
    socket.helloListeners.add(onHello);
    socket.liveListeners.add(onLive);
    socket.changedListeners.add(onChanged);
    socket.configListeners.add(onConfig);
    socket.usageListeners.add(onUsage);
    onStatus(socket.status);
    return () => {
      socket.jobListeners.delete(onJob);
      socket.statusListeners.delete(onStatus);
      socket.helloListeners.delete(onHello);
      socket.liveListeners.delete(onLive);
      socket.changedListeners.delete(onChanged);
      socket.configListeners.delete(onConfig);
      socket.usageListeners.delete(onUsage);
    };
  }, [qc, router]);

  // Title badge: "(1) ExUI" while something waits for you; the Dock / Home Screen icon too.
  const waiting = useApp((s) => Object.values(s.live).filter((l) => l.state === "awaiting_input").length);
  useEffect(() => setAppBadge(waiting), [waiting]);
  useEffect(() => {
    // Next resets <title> on navigation, so re-apply the badge whenever the title changes.
    const apply = () => {
      const base = document.title.replace(/^\(\d+\) /, "");
      const want = waiting ? `(${waiting}) ${base}` : base;
      if (document.title !== want) document.title = want;
    };
    apply();
    const observer = new MutationObserver(apply);
    observer.observe(document.head, { subtree: true, childList: true, characterData: true });
    return () => observer.disconnect();
  }, [waiting]);

  // The one-time link replaces the entire login document. Starting an
  // install on that page can leave WebKit stuck in "installing" after the
  // redirect. Register once the signed-in workspace has loaded instead.
  const signedIn = useApp((s) => s.me !== null);
  useEffect(() => {
    if (!signedIn || !window.isSecureContext || !("serviceWorker" in navigator)) return;
    navigator.serviceWorker.register("/sw.js", { scope: "/" }).catch((e) => console.warn("[ExUI] service worker", e));
  }, [signedIn]);

  useEffect(() => {
    if (!("serviceWorker" in navigator) || !window.isSecureContext) return;
    // A notification was clicked while this window was open: go to its session here.
    const onMessage = (e: MessageEvent) => {
      const msg = e.data as { type?: string; url?: string } | null;
      if (msg?.type !== "open" || typeof msg.url !== "string") return;
      const url = new URL(msg.url, location.origin);
      if (url.origin === location.origin) router.push(url.pathname + url.search);
    };
    navigator.serviceWorker.addEventListener("message", onMessage);
    return () => navigator.serviceWorker.removeEventListener("message", onMessage);
  }, [router]);

  // Glass, density and code size changed in another tab apply here too.
  useEffect(followDisplayPrefsFromOtherTabs, []);
  useEffect(followVisualViewport, []);
  useEffect(trackDialogOpeners, []);
  return null;
}

type BadgingNavigator = Navigator & { setAppBadge?(count?: number): Promise<void>; clearAppBadge?(): Promise<void> };

/** The count on the installed app's icon (Dock, Home Screen), where the browser supports it. */
function setAppBadge(count: number) {
  const nav = navigator as BadgingNavigator;
  const done = count > 0 ? nav.setAppBadge?.(count) : nav.clearAppBadge?.();
  // Not installed as an app, or permission not granted: nothing to show, nothing to fix.
  done?.catch(() => {});
}

export function Providers({ children }: { children: React.ReactNode }) {
  const [qc] = useState(
    () =>
      new QueryClient({
        defaultOptions: { queries: { staleTime: 15_000, retry: 1, refetchOnWindowFocus: true } },
      }),
  );
  return (
    <QueryClientProvider client={qc}>
      <Tooltip.Provider delayDuration={350}>
        <Wiring />
        <GlassProvider>{children}</GlassProvider>
      </Tooltip.Provider>
    </QueryClientProvider>
  );
}
