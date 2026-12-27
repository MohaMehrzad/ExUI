import type { RateWindow, UsageReply } from "@/lib/control/queries";

export const USAGE_POLL_MS = 30_000;
export const usageKey = ["control", "usage"] as const;
const MINUTE = 60_000;

export function historyWindow(now: number) {
  const day = (stamp: number) => new Date(stamp).toISOString().slice(0, 10);
  // Both bounds are inclusive UTC dates.
  return { since: day(now - 29 * 86_400_000), through: day(now) };
}

export function usageTime(timestamp: number, full = false) {
  return new Date(timestamp).toLocaleString(undefined, {
    weekday: "short", month: "short", day: "numeric", hour: "numeric", minute: "2-digit",
    ...(full ? { timeZoneName: "short" } : {}),
  });
}

export function latestUsage(previous: UsageReply | undefined, next: UsageReply): UsageReply {
  // The account query and a streaming update may finish in either order.
  return previous?.observedAt && next.observedAt && previous.observedAt > next.observedAt ? previous : next;
}

function durationLabel(key: string, minutes: number | null) {
  if (!minutes) return key === "primary" ? "Primary" : "Secondary";
  if (minutes === 10080) return "Weekly";
  if (minutes === 1440) return "Daily";
  if (minutes % 1440 === 0) return minutes / 1440 + "d";
  if (minutes % 60 === 0) return minutes / 60 + "h";
  return minutes + "m";
}

export interface UsageWindow {
  key: string;
  observedAt: number;
  label: string;
  used: number;
  left: number;
  minutes: number | null;
  reset: number | null;
}

/** Never infer a fresh allowance from a reset that passed while offline. */
export function usageWindows(data: UsageReply | undefined, now: number): UsageWindow[] {
  if (!data?.rate_limits_available || data.refreshFailed) return [];
  const windows: UsageWindow[] = [];
  for (const key of ["primary", "secondary"]) {
    const window: RateWindow | null | undefined = data.rate_limits?.[key];
    const used = window?.utilization;
    if (typeof used !== "number" || !Number.isFinite(used) || used < 0 || used > 100) continue;
    const duration = window?.windowDurationMins;
    const minutes = duration && Number.isSafeInteger(duration) && duration > 0 ? duration : null;
    const seconds = window?.resets_at;
    const reset = seconds && Number.isSafeInteger(seconds) && seconds > 0 && seconds < 1e11 ? seconds * 1000 : null;
    if (reset && reset <= now) continue;
    const observedAt = window?.observedAt ?? data.observedAt ?? 0;
    windows.push({ key, observedAt, label: durationLabel(key, minutes), used, left: Number((100 - used).toFixed(6)), minutes, reset });
  }
  return windows;
}

export type Forecast =
  | { kind: "stale" }
  | { kind: "reached" }
  | { kind: "unavailable" }
  | { kind: "limit" | "reset"; at: number; projectedPercent: number; uncertain: boolean };

export function forecastUsage(window: UsageWindow, now: number): Forecast {
  const { minutes, reset, used, observedAt } = window;
  if (!Number.isFinite(observedAt) || now - observedAt > 3 * USAGE_POLL_MS || observedAt > now + MINUTE || (reset && reset <= now)) {
    return { kind: "stale" };
  }
  if (used === 100) return { kind: "reached" };
  if (!reset || !minutes || !used) return { kind: "unavailable" };

  // Freeze the pace at the measurement, including idle time within the window.
  const duration = minutes * MINUTE;
  const start = reset - duration;
  const elapsed = observedAt - start;
  if (elapsed < MINUTE || elapsed >= duration) return { kind: "unavailable" };
  const projectedPercent = used * duration / elapsed;
  const limit = start + elapsed * 100 / used;
  if (limit <= now) return { kind: "unavailable" };
  // A half-point change to a rounded reading could reverse which event comes first.
  const uncertain = Math.abs(used - elapsed / duration * 100) <= 0.5;
  return limit < reset
    ? { kind: "limit", at: limit, projectedPercent, uncertain }
    : { kind: "reset", at: reset, projectedPercent, uncertain };
}
