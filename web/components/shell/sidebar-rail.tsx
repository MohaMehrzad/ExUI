"use client";

import clsx from "clsx";
import { BookOpen, LayoutGrid, PanelLeftOpen, Search, Settings, SquarePen } from "lucide-react";
import Link from "next/link";
import { useRouter, useSearchParams } from "next/navigation";
import { Suspense } from "react";
import { Logo } from "@/components/logo";
import { IconButton, StatusDot, Tooltip } from "@/components/ui";
import { useSessionsList } from "@/lib/queries";
import { useApp, useCan } from "@/lib/store";
import type { RunState } from "@/lib/types";

const BUSY: RunState[] = ["running", "awaiting_input", "starting"];
const STATE_TEXT: Partial<Record<RunState, string>> = { running: "working", awaiting_input: "needs you", starting: "starting" };

/** The narrow sidebar: navigation icons and the sessions that are busy or waiting for you. */
export function SidebarRail({ expandLabel, onExpand, onGuide }: { expandLabel: string; onExpand(): void; onGuide(): void }) {
  const router = useRouter();
  const canChat = useCan("chat");
  const setPalette = useApp((s) => s.setPalette);
  const connection = useApp((s) => s.connection);
  return (
    <nav data-glass-skip="" aria-label="Sessions" className="floating-sidebar my-2 ml-2 flex w-14 shrink-0 flex-col items-center gap-1 overflow-y-auto rounded-pane py-2 [&>*]:shrink-0 short:my-1 short:ml-1 short:w-[52px] short:py-1.5">
      <Link href="/" aria-label="ExUI home" className="mb-1 flex size-9 items-center justify-center rounded-control">
        <Logo />
      </Link>
      <IconButton label={expandLabel} onClick={onExpand}>
        <PanelLeftOpen className="size-4" />
      </IconButton>
      {canChat && (
        <IconButton label="New session" onClick={() => router.push("/")}>
          <SquarePen className="size-4" />
        </IconButton>
      )}
      <IconButton label="Search" onClick={() => setPalette(true)}>
        <Search className="size-4" />
      </IconButton>
      <IconButton label="Board" onClick={() => router.push("/board")}>
        <LayoutGrid className="size-4" />
      </IconButton>
      <Suspense>
        <ActiveSessions />
      </Suspense>
      <div className="flex-1" />
      <IconButton label="Getting started" onClick={onGuide}>
        <BookOpen className="size-4" />
      </IconButton>
      <Tooltip content="Control Center" side="right">
        <Link
          href="/control"
          aria-label="Control Center"
          className="flex size-8 items-center justify-center rounded-control text-fg-muted transition-colors hover:bg-hover hover:text-fg pointer-coarse:size-10"
        >
          <Settings className="size-4" aria-hidden />
        </Link>
      </Tooltip>
      <span
        role="status"
        aria-label={connection === "open" ? "Connected" : "Reconnecting"}
        title={connection === "open" ? "Connected" : connection === "connecting" ? "Connecting…" : "Offline — reconnecting"}
        className={clsx("mb-1 mt-1 size-2 rounded-full", connection === "open" ? "bg-ok" : connection === "connecting" ? "bg-warn" : "bg-danger")}
      />
    </nav>
  );
}

function ActiveSessions() {
  const router = useRouter();
  const activeId = useSearchParams().get("id");
  const { data: sessions } = useSessionsList();
  const live = useApp((s) => s.live);
  const busy = (sessions ?? []).filter((s) => BUSY.includes(live[s.sessionId]?.state as RunState)).slice(0, 8);
  if (!busy.length) return null;
  return (
    <>
      <div className="my-1 h-px w-6 bg-edge" aria-hidden />
      {busy.map((s) => {
        const state = live[s.sessionId]!.state;
        const title = live[s.sessionId]?.title ?? s.title;
        return (
          <Tooltip key={s.sessionId} content={title} side="right">
            <button
              type="button"
              aria-label={`${title} (${STATE_TEXT[state] ?? state})`}
              aria-current={s.sessionId === activeId ? "page" : undefined}
              onClick={() => router.push(`/s?id=${s.sessionId}`)}
              className={clsx(
                "relative flex size-9 pointer-coarse:size-11 items-center justify-center rounded-control text-[13px] font-medium transition-colors",
                s.sessionId === activeId ? "bg-press text-fg" : "text-fg-muted hover:bg-hover hover:text-fg",
              )}
            >
              <span aria-hidden>{(title.trim()[0] ?? "?").toUpperCase()}</span>
              <StatusDot state={state} className="absolute right-1 top-1 ring-2 ring-(--pane-bg)" />
            </button>
          </Tooltip>
        );
      })}
    </>
  );
}
