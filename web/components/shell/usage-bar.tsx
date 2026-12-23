"use client";

import clsx from "clsx";
import { CalendarClock, ChevronDown, Gauge, RefreshCw, X } from "lucide-react";
import { Popover } from "radix-ui";
import { IconButton } from "@/components/ui";
import { useUsage } from "@/lib/control/queries";
import { useApp } from "@/lib/store";
import { forecastUsage, usageTime, type Forecast, type UsageWindow } from "@/lib/usage";

function Outlook({ forecast, reset }: { forecast: Forecast; reset: number | null }) {
  if (forecast.kind === "stale") return <span className="text-warn">Last known usage</span>;
  if (forecast.kind === "reached") return <span className="text-danger">Limit reached{reset ? " · Resets " + usageTime(reset) : ""}</span>;
  if (forecast.kind === "unavailable") return reset ? "Resets " + usageTime(reset) : "Forecast unavailable";
  if (forecast.kind === "limit") return <span className="text-warn">Est. limit {usageTime(forecast.at)}</span>;
  return (forecast.uncertain ? "May reset first · " : "Resets first · ") + usageTime(forecast.at);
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
          <h2 className="font-semibold">{window.label} usage</h2>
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
  return (
    <Popover.Root>
      <Popover.Trigger asChild>
        <button type="button" className="@container/limit min-w-0 flex-1 rounded-control px-2 py-1 text-left transition-colors hover:bg-hover data-[state=open]:bg-hover">
          <span className="flex flex-col gap-0.5 @min-[520px]/limit:flex-row @min-[520px]/limit:items-center @min-[520px]/limit:gap-4">
            <span className="flex min-w-0 flex-1 items-center gap-2 whitespace-nowrap @min-[370px]/limit:gap-3">
              <span className="font-semibold">{window.label}</span>
              <span aria-hidden className="h-1.5 min-w-3 flex-1 overflow-hidden rounded-full bg-press">
                <span
                  className={clsx("block h-full rounded-full motion-safe:transition-[width] motion-safe:duration-300",
                    window.used >= 90 ? "bg-danger" : window.used >= 70 ? "bg-warn" : "bg-accent")}
                  style={{ width: window.used + "%" }}
                />
              </span>
              <span className="font-medium">{window.used}% used</span>
              <span className="text-fg-muted">{window.left}% left</span>
            </span>
            <span className="flex items-center gap-1 text-[11.5px] text-fg-muted @min-[370px]/limit:text-xs">
              <CalendarClock className="mr-0.5 hidden size-3.5 shrink-0 @min-[340px]/limit:block" aria-hidden />
              <Outlook forecast={forecast} reset={window.reset} />
              <ChevronDown className="ml-auto size-3 shrink-0" aria-hidden />
            </span>
          </span>
        </button>
      </Popover.Trigger>
      <UsageDetails window={window} forecast={forecast} />
    </Popover.Root>
  );
}

export function UsageBar() {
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
      className="glass-pane flex min-h-10 shrink-0 items-center gap-1 border-b border-edge px-1 py-0.5 pt-[max(2px,env(safe-area-inset-top))] text-xs tabular-nums @min-[720px]/workspace:px-3 @min-[900px]/workspace:text-[13px]"
    >
      <span className="mr-2 hidden items-center gap-1.5 border-r border-edge-strong pr-3 font-medium text-fg-muted @min-[840px]/workspace:flex">
        <Gauge className="size-4" aria-hidden /> Usage
      </span>
      {meters.length ? (
        <div className="flex min-w-0 flex-1 flex-col divide-y divide-edge @min-[640px]/workspace:flex-row @min-[640px]/workspace:divide-x @min-[640px]/workspace:divide-y-0">
          {meters.map((meter) => <UsageMeter key={meter.window.key} {...meter} />)}
        </div>
      ) : (
        <span role="status" className="min-w-0 flex-1 px-2 text-fg-muted">
          {isPending ? "Checking Codex usage…" : failed ? "Couldn’t refresh usage" : data?.rate_limits_available ? "Waiting for updated usage" : "Usage unavailable for this account"}
        </span>
      )}
      {live && (
        <span className="ml-2 hidden items-center gap-1.5 text-xs text-fg-muted @min-[900px]/workspace:flex">
          <span className="size-1.5 rounded-full bg-ok" aria-hidden /> Live
        </span>
      )}
      <IconButton size="sm" label="Refresh usage" onClick={() => void refetch()} disabled={isFetching}>
        <RefreshCw className={clsx("size-3.5", isFetching && "motion-safe:animate-spin")} aria-hidden />
      </IconButton>
    </section>
  );
}
