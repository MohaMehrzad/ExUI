"use client";

import clsx from "clsx";
import { GitBranch } from "lucide-react";
import Link from "next/link";
import { useMemo } from "react";
import { usePageHeader } from "@/components/shell/header-slot";
import { StatusDot } from "@/components/ui";
import { boardColumns, type BoardCard, type BoardColumn } from "@/lib/board";
import { basename, formatCost, plural, relativeTime } from "@/lib/format";
import { useSessionsList } from "@/lib/queries";
import { useApp } from "@/lib/store";

/**
 * Mission Control: every session by what it needs from you. The columns are the question "where
 * should I look?": what waits for an answer, what's working, what runs in your terminal, and what
 * finished lately (to review).
 */
export function Board() {
  usePageHeader(<span className="px-1 text-[14px] font-medium">Board</span>);
  const { data: sessions, isLoading } = useSessionsList();
  const live = useApp((s) => s.live);
  const columns = useMemo(() => boardColumns(sessions ?? [], live), [sessions, live]);
  return (
    <div className="min-h-0 flex-1 overflow-y-auto">
      <div className="grid gap-4 p-4 @2xl/workspace:grid-cols-2 @6xl/workspace:grid-cols-4 @2xl/workspace:p-6">
        {columns.map((c) => (
          <Column key={c.id} column={c} loading={isLoading && !sessions} />
        ))}
      </div>
    </div>
  );
}

function Column({ column, loading }: { column: BoardColumn; loading: boolean }) {
  const urgent = column.id === "needs" && column.cards.length > 0;
  return (
    <section aria-labelledby={`col-${column.id}`} className="flex min-w-0 flex-col gap-2">
      <h2 id={`col-${column.id}`} className="flex items-center gap-2 px-1 text-[13px] font-medium text-fg-muted">
        {column.title}
        {column.cards.length > 0 && (
          <span className={clsx("rounded px-1.5 text-[11px] tabular-nums", urgent ? "bg-warn-soft text-warn" : "bg-hover text-fg-muted")}>{column.cards.length}</span>
        )}
      </h2>
      {loading ? (
        <div className="space-y-2" aria-hidden>
          {[0, 1].map((i) => (
            <div key={i} className="skeleton h-20 rounded-well" />
          ))}
        </div>
      ) : column.cards.length === 0 ? (
        <p className="rounded-well border border-dashed border-edge px-3 py-4 text-center text-[12.5px] text-fg-faint">{column.empty}</p>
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
        "glass-raised block rounded-well border px-3.5 py-3 transition-colors hover:border-edge-strong focus-visible:outline-2 focus-visible:outline-accent",
        urgent ? "border-warn/45" : "border-edge",
      )}
    >
      <div className="flex items-start gap-2">
        {state && <StatusDot state={state} className="mt-1.5 shrink-0" />}
        <span className="line-clamp-2 min-w-0 flex-1 text-[13.5px] font-medium leading-snug">{live?.title ?? s.title}</span>
      </div>
      <div className="mt-1.5 flex flex-wrap items-center gap-x-3 gap-y-1 text-[12px] text-fg-faint">
        <span className="truncate">{basename(s.cwd)}</span>
        {s.gitBranch && (
          <span className="flex min-w-0 items-center gap-1">
            <GitBranch className="size-3 shrink-0" aria-hidden />
            <span className="truncate">{s.gitBranch}</span>
          </span>
        )}
        {urgent && live && live.pending > 0 && <span className="text-warn">{plural(live.pending, "request")}</span>}
        {cost && <span className="tabular-nums">{cost}</span>}
        <span className="ml-auto tabular-nums">{relativeTime(s.updatedAt)}</span>
      </div>
    </Link>
  );
}
