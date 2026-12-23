import { describe, expect, it } from "vitest";
import { plural, relativeTime, timeAgo } from "@/lib/format";

const NOW = Date.parse("2026-12-08T12:00:00Z");
const ago = (ms: number) => NOW - ms;

describe("timeAgo", () => {
  it("reads as a sentence, never 'now ago'", () => {
    expect(timeAgo(ago(10_000), NOW)).toBe("just now");
    expect(timeAgo(ago(5 * 60_000), NOW)).toBe("5m ago");
    expect(timeAgo(ago(3 * 3_600_000), NOW)).toBe("3h ago");
    expect(timeAgo(ago(2 * 86_400_000), NOW)).toBe("2d ago");
  });
  it("shows a date (without 'ago') past a week", () => {
    const out = timeAgo(ago(30 * 86_400_000), NOW);
    expect(out).not.toMatch(/ago$/);
    expect(out).toBe(relativeTime(ago(30 * 86_400_000), NOW));
  });
  it("is empty for missing or broken input", () => {
    expect(timeAgo(null, NOW)).toBe("");
    expect(timeAgo("not a date", NOW)).toBe("");
  });
});

describe("plural", () => {
  it("counts in words", () => {
    expect(plural(1, "session")).toBe("1 session");
    expect(plural(0, "session")).toBe("0 sessions");
    expect(plural(2, "match", "matches")).toBe("2 matches");
  });
});
