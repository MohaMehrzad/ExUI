"use client";

import clsx from "clsx";
import { Activity, ArrowUpRight, CheckCheck, Clock3, Folder, GitBranch, MessageCircleQuestion, Plus, SquareTerminal } from "lucide-react";
import Link from "next/link";
import { useMemo } from "react";
import { usePageHeader } from "@/components/shell/header-slot";
import { ErrorBox } from "@/components/control/kit";
import { StatusDot } from "@/components/ui";
import { boardColumns, type BoardCard, type BoardColumn } from "@/lib/board";
import { basename, formatCost, plural, relativeTime } from "@/lib/format";
import { useSessionsList } from "@/lib/queries";
import { useApp, useCan } from "@/lib/store";

/**
 * Mission Control: every session by what it needs from you. The columns are the question "where
 * should I look?": what waits for an answer, what's working, what runs in your terminal, and what
 * finished lately (to review).
 */
export function Board() {
  usePageHeader(<span className="px-1 text-sm font-semibold">Board</span>);
  const canChat = useCan("chat");
  const { data: sessions, isPending, isPaused, error: readError, refetch } = useSessionsList();
  const error = readError ?? (isPaused ? new Error("Waiting for the connection to return.") : null);
  const live = useApp((s) => s.live);
  const columns = useMemo(() => boardColumns(sessions ?? [], live), [sessions, live]);
  const waiting = columns.find((column) => column.id === "needs")?.cards.length ?? 0;
  const hasSessions = columns.some((column) => column.cards.length);
  return (
    <div className="min-h-0 flex-1 overflow-y-auto">
      <div className="mx-auto max-w-[1520px] px-4 py-5 @2xl/workspace:px-7 @2xl/workspace:py-8">
        <div className="mb-6 flex flex-wrap items-center justify-between gap-3 @2xl/workspace:mb-9">
          <div>
            <h1 className="text-[clamp(1.85rem,4cqi,2.25rem)] font-semibold tracking-[-.045em]">Session board</h1>
            <p className="mt-2 text-[.91rem] leading-relaxed text-fg-muted">
              {error || isPending ? "Your sessions, grouped by activity." :
                waiting ? `${plural(waiting, "session")} ${waiting === 1 ? "needs" : "need"} your input. Open one to see the request.` :
                  hasSessions ? "Open a session to check its progress." :
                    canChat ? "Start a session to follow its progress here." : "You’ll see active and recent sessions here."}
            </p>
          </div>
          {canChat && (
            <Link href="/" className="action ink-action inline-flex items-center gap-2 text-sm font-semibold hover:opacity-90 @4xl/workspace:hidden">
              <Plus className="size-4" aria-hidden /> New session
            </Link>
          )}
        </div>
        {error && <div className="p-4"><ErrorBox title={sessions ? "Couldn’t refresh sessions. Showing the previous results." : "Couldn’t load sessions"} error={error} retry={() => refetch()} /></div>}
        {(!error || sessions) && <div className="grid items-start gap-4 @2xl/workspace:grid-cols-2 @6xl/workspace:grid-cols-4">
          {columns.map((c) => (
            <Column key={c.id} column={c} loading={isPending && !sessions} />
          ))}
        </div>}
      </div>
    </div>
  );
}

function Column({ column, loading }: { column: BoardColumn; loading: boolean }) {
  const Icon = { needs: MessageCircleQuestion, working: Activity, elsewhere: SquareTerminal, recent: CheckCheck }[column.id];
  const urgent = column.id === "needs" && column.cards.length > 0;
  return (
    <section aria-labelledby={`col-${column.id}`} className={clsx("flex min-w-0 flex-col gap-3 rounded-pane border border-edge bg-(--pane-bg) p-3 shadow-raised", !column.cards.length && "order-last @2xl/workspace:order-none", urgent && "border-warn/40")}>
      <h2 id={`col-${column.id}`} className="flex items-center gap-2 px-1 pt-1 text-[.94rem] font-semibold">
        <span className={clsx("grid size-8 shrink-0 place-items-center rounded-full", urgent ? "bg-warn-soft text-warn" : "bg-hover text-fg-muted")}>
          <Icon className="size-[17px]" aria-hidden />
        </span>
        {column.title}
        {column.cards.length > 0 && (
          <span className={clsx("ml-auto rounded-full px-2 py-0.5 text-xs tabular-nums", urgent ? "bg-warn-soft text-warn" : "bg-hover text-fg-muted")}>{column.cards.length}</span>
        )}
      </h2>
      {loading ? (
        <div className="space-y-2" aria-hidden>
          {[0, 1].map((i) => (
            <div key={i} className="skeleton h-20 rounded-well" />
          ))}
        </div>
      ) : column.cards.length === 0 ? (
        <p className="px-1.5 pb-1 text-[.82rem] leading-relaxed text-fg-muted @2xl/workspace:min-h-16">{column.empty}</p>
      ) : (
        <ul className="space-y-2">
          {column.cards.map((card) => (
            <li key={card.session.sessionId}>
              <Card card={card} urgent={urgent} />
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

function Card({ card, urgent }: { card: BoardCard; urgent: boolean }) {
  const { session: s, live } = card;
  const state = live?.state ?? (s.external ? "running" : null);
  const cost = formatCost(s.costUsd);
  return (
    <Link
      href={`/s?id=${s.sessionId}`}
      className={clsx(
        "glass-raised group block rounded-well border px-3.5 py-3 transition-colors hover:border-edge-strong focus-visible:outline-2 focus-visible:outline-accent",
        urgent ? "border-warn/45" : "border-edge",
      )}
    >
      <div className="flex items-start gap-2">
        {state && <StatusDot state={state} className="mt-1.5 shrink-0" />}
        <span className="line-clamp-3 min-w-0 flex-1 text-sm font-semibold leading-snug wrap-anywhere">{live?.title || s.title || "New session"}</span>
        <ArrowUpRight className="mt-0.5 size-3.5 shrink-0 text-fg-faint group-hover:text-fg" aria-hidden />
      </div>
      <div className="mt-3 flex flex-wrap items-center gap-x-3 gap-y-1.5 text-xs text-fg-muted">
        {s.cwd && <span title={s.cwd} className="flex min-w-0 items-center gap-1"><Folder className="size-3 shrink-0" aria-hidden /><span className="truncate">{basename(s.cwd)}</span></span>}
        {s.gitBranch && (
          <span className="flex min-w-0 items-center gap-1">
            <GitBranch className="size-3 shrink-0" aria-hidden />
            <span className="truncate">{s.gitBranch}</span>
          </span>
        )}
        {urgent && live && live.pending > 0 && <span className="text-warn">{plural(live.pending, "request")}</span>}
        {cost && <span className="tabular-nums">{cost}</span>}
        {s.updatedAt && <span className="ml-auto flex items-center gap-1 tabular-nums"><Clock3 className="size-3" aria-hidden />{relativeTime(s.updatedAt)}</span>}
      </div>
    </Link>
  );
}
