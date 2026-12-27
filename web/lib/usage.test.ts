import { describe, expect, it } from "vitest";
import { forecastUsage, historyWindow, latestUsage, usageWindows, type UsageWindow } from "@/lib/usage";

const hour = 3_600_000;
const now = Date.parse("2026-12-19T07:30:00Z");
const short: UsageWindow = {
  key: "primary", label: "5h", minutes: 300, used: 50, left: 50, observedAt: now, reset: now + 3 * hour,
};
const weekly = { utilization: 11, windowDurationMins: 10080, resets_at: now / 1000 + 6 * 86400 };
const account = { rate_limits_available: true, observedAt: now, rate_limits: { primary: weekly, secondary: null } };

it("uses 30 inclusive UTC dates across midnight and leap day", () => {
  expect(historyWindow(Date.parse("2024-03-29T23:59:59Z"))).toEqual({ since: "2024-02-29", through: "2024-03-29" });
  expect(historyWindow(Date.parse("2024-03-29T17:00:00-07:00"))).toEqual({ since: "2024-03-01", through: "2024-03-30" });
});

describe("account limits", () => {
  it("labels a single weekly primary and derives the exact remaining percentage", () => {
    expect(usageWindows(account, now)).toEqual([{
      key: "primary", label: "Weekly", used: 11, left: 89, minutes: 10080, reset: now + 144 * hour, observedAt: now,
    }]);
  });

  it("does not turn an absent, malformed or expired reading into a new allowance", () => {
    expect(usageWindows(undefined, now)).toEqual([]);
    expect(usageWindows({ ...account, refreshFailed: true }, now)).toEqual([]);
    expect(usageWindows(account, now + 144 * hour)).toEqual([]);
    for (const utilization of [null, -1, 101, NaN, Infinity]) {
      expect(usageWindows({ ...account, rate_limits: { secondary: { ...weekly, utilization } } }, now)).toEqual([]);
    }
  });

  it("retains decimal precision and accepts a secondary without a primary", () => {
    const secondary = { utilization: 66.7, windowDurationMins: null, resets_at: null };
    expect(usageWindows({ ...account, rate_limits: { secondary } }, now)).toMatchObject([{ label: "Secondary", used: 66.7, left: 33.3 }]);
  });

  it("keeps the previous measurement time for a window omitted by a sparse push", () => {
    const reading = { ...account, rate_limits: { primary: { ...weekly, observedAt: now - hour } } };
    const [window] = usageWindows(reading, now);
    expect(forecastUsage(window!, now).kind).toBe("stale");
  });

  it("rejects an out-of-order reply and accepts a newer account reset", () => {
    expect(latestUsage(account, { observedAt: now - 1 })).toBe(account);
    const cleared = { observedAt: now + 1, refreshFailed: true };
    expect(latestUsage(account, cleared)).toBe(cleared);
  });
});

describe("forecast at the measured pace", () => {
  it("projects across midnight and stays fixed between readings", () => {
    const result = forecastUsage(short, now);
    expect(result).toEqual({ kind: "limit", at: now + 2 * hour, projectedPercent: 125, uncertain: false });
    expect(forecastUsage(short, now + 20_000)).toEqual(result);
  });

  it("uses the reset date when the allowance would last beyond it", () => {
    expect(forecastUsage({ ...short, used: 20 }, now)).toEqual({ kind: "reset", at: short.reset, projectedPercent: 50, uncertain: false });
  });

  it("marks a near tie at whole-percent resolution and handles an exhausted window", () => {
    expect(forecastUsage({ ...short, used: 40 }, now)).toMatchObject({ kind: "reset", uncertain: true });
    expect(forecastUsage({ ...short, used: 100 }, now).kind).toBe("reached");
  });

  it("preserves an uncertain estimated day instead of substituting the weekly reset", () => {
    const early = { ...short, minutes: 10080, reset: now + 167 * hour, used: 1 };
    expect(forecastUsage(early, now)).toMatchObject({ kind: "limit", at: now + 99 * hour, uncertain: true });
  });

  it("suppresses predictions with no pace, incomplete timing, or a future start", () => {
    for (const patch of [{ used: 0 }, { reset: null }, { minutes: null }, { reset: now + 5 * hour - 500 }, { reset: now + 6 * hour }]) {
      expect(forecastUsage({ ...short, ...patch }, now).kind).toBe("unavailable");
    }
  });

  it("does not project stale measurements, clock skew or a passed estimate", () => {
    expect(forecastUsage(short, now + 91_000).kind).toBe("stale");
    expect(forecastUsage(short, now - 61_000).kind).toBe("stale");
    expect(forecastUsage({ ...short, used: 99, reset: now + 5 * hour - 120_000 }, now + 3000).kind).toBe("unavailable");
  });
});
