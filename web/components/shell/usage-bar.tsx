"use client";

import clsx from "clsx";
import { ChevronDown, RefreshCw, X } from "lucide-react";
import { Popover } from "radix-ui";
import { GlassPanel } from "@/components/glass";
import { IconButton } from "@/components/ui";
import { useUsage } from "@/lib/control/queries";
import { useApp } from "@/lib/store";
import { forecastUsage, usageTime, type Forecast, type UsageWindow } from "@/lib/usage";

function UsageTime({ at, compact }: { at: number; compact: boolean }) {
  if (!compact) return usageTime(at);
  const short = new Date(at).toLocaleString(undefined, { weekday: "short", hour: "2-digit", minute: "2-digit", hourCycle: "h23" });
  return (
    <time dateTime={new Date(at).toISOString()} title={usageTime(at, true)}>
      <span className="hidden @min-[230px]/limit:inline">{usageTime(at)}</span>
      <span className="@min-[230px]/limit:hidden">{short}</span>
    </time>
  );
}

function Outlook({ forecast, reset, compact = false }: { forecast: Forecast; reset: number | null; compact?: boolean }) {
  if (forecast.kind === "stale") return <span className="text-warn">Last known usage</span>;
  if (forecast.kind === "reached") return <span className="text-danger">Limit reached{reset ? <> · Resets <UsageTime at={reset} compact={compact} /></> : ""}</span>;
  if (forecast.kind === "unavailable") return reset ? <>Resets <UsageTime at={reset} compact={compact} /></> : "Forecast unavailable";
  if (forecast.kind === "limit") return <span className="text-warn">Est. limit <UsageTime at={forecast.at} compact={compact} /></span>;
  return <>{forecast.uncertain ? "May reset first · " : "Resets first · "}<UsageTime at={forecast.at} compact={compact} /></>;
}

function UsageDetails({ window, forecast }: { window: UsageWindow; forecast: Forecast }) {
  return (
    <Popover.Portal>
      <Popover.Content
        aria-label={window.label + " usage details"}
        sideOffset={6}
        collisionPadding={10}
        className="glass-float z-50 max-h-(--radix-popover-content-available-height) w-[min(340px,calc(100vw-20px))] overflow-auto rounded-well border border-edge p-4 text-[13px] shadow-float"
      >
        <div className="mb-2 flex items-center justify-between gap-2">
          <h2 className="text-base font-semibold">Codex usage · {window.label === "5h" ? "5 hours" : window.label}</h2>
          <Popover.Close asChild>
            <IconButton label="Close usage details" size="sm"><X className="size-4" aria-hidden /></IconButton>
          </Popover.Close>
        </div>
        <p className="font-medium tabular-nums">{window.used}% used · {window.left}% left</p>
        <p className="mt-1 text-fg-muted">{window.reset ? "Resets " + usageTime(window.reset, true) : "No reset time reported."}</p>
        <div className="my-3 border-y border-edge py-3">
          <p className="font-medium">
            {forecast.kind === "unavailable" ? "Forecast unavailable" : <Outlook forecast={forecast} reset={null} />}
          </p>
          <p className="mt-1 text-fg-muted">
            {forecast.kind === "limit" && !forecast.uncertain && "At your average pace since this window started, you’ll use the full allowance before it resets."}
            {forecast.kind === "reset" && !forecast.uncertain && "At your average pace since this window started, you’ll have about " + Math.round(100 - forecast.projectedPercent) + "% left at reset."}
            {"uncertain" in forecast && forecast.uncertain && "This estimate uses your average pace since the window started. Rounding in the reported percentage could change whether you run out before reset."}
            {forecast.kind === "unavailable" && "A forecast needs a current reset time, the window length and enough measured usage."}
            {forecast.kind === "stale" && "Waiting for a fresh reading from Codex."}
            {forecast.kind === "reached" && "Codex reported 100% usage for this window."}
          </p>
        </div>
        {window.observedAt > 0 && <p className="text-xs text-fg-muted">Checked {usageTime(window.observedAt, true)}</p>}
      </Popover.Content>
    </Popover.Portal>
  );
}

function UsageMeter({ window, forecast }: { window: UsageWindow; forecast: Forecast }) {
  const color = window.used >= 90 ? "text-danger" : window.used >= 70 ? "text-warn"
    : window.key === "primary" ? "text-(--gauge)" : "text-(--gauge-long)";
  return (
    <Popover.Root>
      <Popover.Trigger asChild>
        <button type="button" className="@container/limit relative min-w-0 flex-1 rounded-[1.35rem] px-1.5 py-1 text-left transition-colors hover:bg-hover data-[state=open]:bg-hover @min-[640px]/workspace:px-3">
          <span className="flex h-full items-center gap-2.5">
            <svg viewBox="0 0 36 36" className="hidden size-8 shrink-0 -rotate-90 @min-[262px]/limit:block" aria-hidden="true" fill="none" strokeWidth="3.75">
              <circle cx="18" cy="18" r="15" className="stroke-press" />
              {window.used > 0 && <circle cx="18" cy="18" r="15" stroke="currentColor" strokeLinecap="round"
                pathLength="100" strokeDasharray={window.used + " 100"}
                className={clsx(color, "motion-safe:transition-[stroke-dasharray] motion-safe:duration-300")} />}
            </svg>
            <span className="flex min-w-0 flex-1 flex-col justify-center gap-0.5 leading-snug wrap-anywhere">
              <span className="usage-summary flex flex-wrap items-center gap-x-1.5 @min-[200px]/limit:gap-x-2">
                <span className="flex w-full items-center gap-1 font-bold @min-[202px]/limit:w-auto">
                  <span className={clsx("size-1.5 shrink-0 rounded-full bg-current @min-[262px]/limit:hidden", color)} aria-hidden />
                  {window.label}
                </span>
                <span className="font-medium text-nowrap">{window.used}% used</span>
                <span className="text-nowrap text-fg-muted">{window.left}% left</span>
              </span>
              <span className="usage-forecast text-[.7rem] text-balance text-fg-muted @min-[262px]/limit:text-[.7375rem]">
                <Outlook compact forecast={forecast} reset={window.reset} />
              </span>
            </span>
            <ChevronDown className="hidden size-3.5 shrink-0 text-fg-faint @min-[300px]/limit:block" aria-hidden />
          </span>
        </button>
      </Popover.Trigger>
      <UsageDetails window={window} forecast={forecast} />
    </Popover.Root>
  );
}

export function UsageBar({ start }: { start?: React.ReactNode }) {
  const { data, error, isPending, isFetching, refetch, windows, now } = useUsage({ monitor: true });
  const connection = useApp((s) => s.connection);
  const failed = error || data?.refreshFailed;
  const meters = windows.map((window) => ({
    window,
    forecast: failed || connection !== "open" ? { kind: "stale" } as const : forecastUsage(window, now),
  }));
  const live = meters.length > 0 && meters.every((m) => m.forecast.kind !== "stale");
  return (
    <section
      aria-label="Codex usage"
      data-meters={meters.length}
      className="usage-strip flex shrink-0 items-center justify-center gap-1 px-1.5 pb-1 pt-[max(8px,env(safe-area-inset-top))] text-[.6875rem] tabular-nums @min-[370px]/workspace:text-xs @min-[640px]/workspace:px-4 @min-[760px]/workspace:pt-3 short:py-0.5"
    >
      {start}
      <div className={clsx("liquid flex min-w-0 items-center rounded-[1.65rem] p-1 @min-[600px]/workspace:rounded-[2rem] @min-[600px]/workspace:pr-2",
        meters.length > 1 ? "w-full max-w-[680px]" : meters.length ? "w-full max-w-[410px]" : "gap-2")}>
        <GlassPanel />
        {meters.length ? (
          <div className="flex min-w-0 flex-1 items-stretch [&>button+button]:before:absolute [&>button+button]:before:top-[18%] [&>button+button]:before:left-0 [&>button+button]:before:h-[64%] [&>button+button]:before:w-px [&>button+button]:before:bg-edge-strong">
            {meters.map((meter) => <UsageMeter key={meter.window.key} {...meter} />)}
          </div>
        ) : (
          <span role="status" className="min-w-0 flex-1 px-3 py-1 text-fg-muted">
            {isPending ? "Checking Codex usage…" : failed ? "Couldn’t refresh usage" : data?.rate_limits_available ? "Waiting for updated usage" : "Usage unavailable for this account"}
          </span>
        )}
        <span className="relative">
          <IconButton size="sm" label="Refresh usage" onClick={() => void refetch()} disabled={isFetching}>
            <RefreshCw className={clsx("size-3.5", isFetching && "motion-safe:animate-spin")} aria-hidden />
          </IconButton>
          {live && <span title="Live usage" className="pointer-events-none absolute right-1 top-1 size-1.5 rounded-full bg-ok" aria-label="Live usage" role="img" />}
        </span>
      </div>
    </section>
  );
}
