"use client";

import { useQuery } from "@tanstack/react-query";
import { Gauge, RotateCw } from "lucide-react";
import { ErrorBox, SkeletonRows } from "@/components/control/kit";
import { EmptyState, IconButton } from "@/components/ui";
import { formatTokens } from "@/lib/format";
import { control } from "@/lib/session-controller";
import { parseContextUsage } from "@/lib/session-insights";

// One hue at falling strengths: the legend carries the names, so the bar needs order, not a palette.
const SHADES = ["bg-accent", "bg-accent/75", "bg-accent/55", "bg-accent/40", "bg-accent/30", "bg-accent/20"];

const pct = (n: number, of: number) => `${Math.min(100, (n / of) * 100).toFixed(1)}%`;

/** How full the context window is. Asked from Codex when the tab opens and after each turn. */
export function ContextTab({ sessionId, live, refreshKey }: { sessionId: string; live: boolean; refreshKey: string }) {
  const q = useQuery({
    queryKey: ["context-usage", sessionId, refreshKey],
    queryFn: async () => parseContextUsage(await control(sessionId, "get_context_usage", { detail: "summary" })),
    enabled: live,
    staleTime: 10_000,
    retry: false,
  });

  if (!live) {
    return (
      <EmptyState icon={<Gauge />} title="Context shows while the session runs">
        Send a message to resume the session, and how full Codex&apos;s context is appears here.
      </EmptyState>
    );
  }
  if (q.isLoading) return <SkeletonRows rows={4} />;
  if (q.error) {
    return (
      <div className="p-3">
        <ErrorBox error={q.error} retry={() => void q.refetch()} title="Couldn't read the context usage" />
      </div>
    );
  }
  const u = q.data;
  if (!u) {
    return <EmptyState icon={<Gauge />} title="Codex hasn’t reported the context window yet" />;
  }
  const used = u.categories.filter((c) => c.kind === "used");
  const deferred = u.categories.filter((c) => c.kind === "deferred").reduce((n, c) => n + c.tokens, 0);
  const share = Math.round((u.totalTokens / u.maxTokens) * 100);
  return (
    <div className="p-3">
      <div className="mb-2 flex items-baseline gap-2 px-1">
        <span className="text-[20px] font-semibold tabular-nums tracking-[-0.015em]">{share}% used</span>
        <span className="text-[12.5px] tabular-nums text-fg-muted">
          {formatTokens(u.totalTokens)} of {formatTokens(u.maxTokens)} tokens
        </span>
        <IconButton label="Refresh context usage" size="sm" className="ml-auto" onClick={() => void q.refetch()} disabled={q.isFetching}>
          <RotateCw className="size-3.5" />
        </IconButton>
      </div>
      <div
        role="meter"
        aria-label="Context used"
        aria-valuemin={0}
        aria-valuemax={u.maxTokens}
        aria-valuenow={u.totalTokens}
        aria-valuetext={`${share}% used`}
        className="relative flex h-3 overflow-hidden rounded-full bg-press"
      >
        {used.map((c, i) => (
          <div key={c.id} className={SHADES[i % SHADES.length]} style={{ width: pct(c.tokens, u.maxTokens) }} title={`${c.name}: ${formatTokens(c.tokens)}`} />
        ))}
        {u.compactAt !== null && <div className="absolute inset-y-0 w-px bg-fg/70" style={{ left: pct(u.compactAt, u.maxTokens) }} aria-hidden />}
      </div>
      {u.compactAt !== null && (
        <p className="mt-1.5 px-1 text-[12px] text-fg-faint">
          The line marks where Codex compacts the conversation ({Math.round((u.compactAt / u.maxTokens) * 100)}%).
        </p>
      )}
      <ul className="glass-pane mt-3 overflow-hidden rounded-well border border-edge text-[13px]">
        {used.map((c, i) => (
          <li key={c.id} className="flex items-center gap-2.5 border-b border-edge px-3 py-2 last:border-0">
            <span className={`size-2.5 shrink-0 rounded-sm ${SHADES[i % SHADES.length]}`} aria-hidden />
            <span className="min-w-0 flex-1 truncate">{c.name}</span>
            <span className="tabular-nums text-fg-muted">{formatTokens(c.tokens)}</span>
          </li>
        ))}
      </ul>
      {deferred > 0 && (
        <p className="mt-2 px-1 text-[12px] text-fg-faint">Another {formatTokens(deferred)} tokens of tools load only when Codex needs them.</p>
      )}
    </div>
  );
}
