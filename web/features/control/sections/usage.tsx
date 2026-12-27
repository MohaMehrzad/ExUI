"use client";

import clsx from "clsx";
import { useEffect, useState } from "react";
import { ErrorBox, Meter, Notice, PageHeader, Section, Segmented, SkeletonRows } from "@/components/control/kit";
import { EmptyState } from "@/components/ui";
import { useUsage, useUsageHistory } from "@/lib/control/queries";
import { historyWindow, usageTime } from "@/lib/usage";
import { windowLabel } from "@/lib/codex";
import { basename, plural, formatTokens } from "@/lib/format";

function PlanLimits() {
  const { data, windows, isLoading, error, refetch } = useUsage();
  if (error) return <ErrorBox error={error} retry={() => refetch()} />;
  if (isLoading) return <SkeletonRows rows={2} />;
  if (data?.refreshFailed) return <Notice>Couldn’t refresh plan limits. ExUI will retry automatically.</Notice>;
  if (data?.rate_limits_available && !windows.length) return <Notice>Waiting for updated usage.</Notice>;
  if (!data?.rate_limits_available) {
    return <Notice>Plan limits aren&apos;t available for this account{data?.subscription_type ? "" : " (API key or third-party provider)"}.</Notice>;
  }
  return (
    <Section title="Plan limits" description={data.subscription_type ? `Your ${data.subscription_type} plan. Limits reset on a rolling schedule.` : undefined}>
      <div className="space-y-5 py-4">
        {windows.map((w) => (
          <Meter key={w.key} label={windowLabel(w.key, w.minutes)} value={w.used} detail={w.left + "% left" + (w.reset ? " · Resets " + usageTime(w.reset) : "")} />
        ))}
      </div>
    </Section>
  );
}

function History() {
  const [by, setBy] = useState<"day" | "project" | "model">("day");
  // The day whose label shows on touch screens (no hover there): tap a bar to read it.
  const [pickedDay, setPickedDay] = useState<string | null>(null);
  const [{ since, through }, setWindow] = useState(() => historyWindow(Date.now()));
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout>;
    const refresh = () => {
      const now = Date.now();
      setWindow(historyWindow(now));
      clearTimeout(timer);
      timer = setTimeout(refresh, 86_400_000 - now % 86_400_000);
    };
    refresh();
    document.addEventListener("visibilitychange", refresh);
    return () => {
      clearTimeout(timer);
      document.removeEventListener("visibilitychange", refresh);
    };
  }, []);
  const { data, isLoading, error, refetch } = useUsageHistory(by, since, through);
  const rows = data?.rows ?? [];
  const total = rows.reduce((n, r) => n + r.tokens, 0);
  const max = Math.max(...rows.map((r) => r.tokens), 0.0001);
  return (
    <Section
      title="Last 30 days"
      description="Tokens reported in local Codex history by UTC date. Sessions without readings are excluded."
      actions={
        <Segmented
          label="Group by"
          value={by}
          onChange={setBy}
          options={[
            { value: "day", label: "Day" },
            { value: "project", label: "Project" },
            { value: "model", label: "Model" },
          ]}
        />
      }
    >
      {error ? (
        <div className="py-4">
          <ErrorBox error={error} retry={() => refetch()} />
        </div>
      ) : isLoading ? (
        <SkeletonRows rows={3} />
      ) : rows.length === 0 ? (
        <EmptyState title="No usage recorded in the last 30 days" />
      ) : (
        <div className="py-4">
          <p className="mb-4 text-[13px] text-fg-muted">
            <span className="text-[22px] font-semibold tabular-nums text-fg">{formatTokens(total)} tokens</span> across {plural(data?.sessions ?? 0, "session")}
          </p>
          {by === "day" ? (
            <div className="flex h-32 items-end gap-[3px]" role="img" aria-label={`Daily tokens over the last 30 days, total ${formatTokens(total)}`}>
              {rows.map((r) => (
                <div
                  key={r.key}
                  className="group relative flex h-full flex-1 flex-col justify-end"
                  onPointerDown={(e) => e.pointerType !== "mouse" && setPickedDay((d) => (d === r.key ? null : r.key))}
                >
                  <div
                    className={clsx("min-h-[2px] rounded-t-sm transition-colors", pickedDay === r.key ? "bg-accent" : "bg-accent/80 group-hover:bg-accent")}
                    style={{ height: `${(r.tokens / max) * 100}%` }}
                  />
                  <span
                    className={clsx(
                      "pointer-events-none absolute bottom-full left-1/2 z-10 mb-1 -translate-x-1/2 whitespace-nowrap rounded-md bg-fg px-1.5 py-0.5 text-[11px] text-bg",
                      pickedDay === r.key ? "block" : "hidden group-hover:block",
                    )}
                  >
                    {new Date(r.key + "T12:00:00").toLocaleDateString(undefined, { month: "short", day: "numeric" })} · {formatTokens(r.tokens)}
                  </span>
                </div>
              ))}
            </div>
          ) : (
            <ul className="space-y-2.5">
              {rows.slice(0, 12).map((r) => (
                <li key={r.key}>
                  <div className="mb-1 flex justify-between gap-3 text-[13px]">
                    <span className="min-w-0 truncate" title={r.key}>
                      {by === "project" ? basename(r.key) : r.key}
                    </span>
                    <span className="shrink-0 tabular-nums text-fg-muted">
                      {formatTokens(r.tokens)} tokens · {r.sessions} session{r.sessions === 1 ? "" : "s"}
                    </span>
                  </div>
                  <div className="h-1.5 overflow-hidden rounded-full bg-subtle">
                    <div className="h-full rounded-full bg-accent/80" style={{ width: `${(r.tokens / max) * 100}%` }} />
                  </div>
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
    </Section>
  );
}

export default function Usage() {
  return (
    <>
      <PageHeader title="Usage" description="How much of your plan you've used, and where it went." />
      <PlanLimits />
      <History />
    </>
  );
}
