import { describe, expect, it } from "vitest";
import { DEFAULT_LAYOUT, parseLayout } from "@/lib/layout";
import { SHAPE_QUERIES, shapeFrom } from "@/lib/screen";

const matching = (...queries: string[]) => (q: string) => queries.includes(q);

describe("screen shape", () => {
  it("a phone on its side is short, even though it is also narrow", () => {
    expect(shapeFrom(matching(SHAPE_QUERIES.short, SHAPE_QUERIES.phone))).toBe("short");
  });
  it("an upright phone is a phone", () => {
    expect(shapeFrom(matching(SHAPE_QUERIES.phone))).toBe("phone");
  });
  it("a rotated monitor is tall; anything else is wide", () => {
    expect(shapeFrom(matching(SHAPE_QUERIES.tall))).toBe("tall");
    expect(shapeFrom(matching())).toBe("wide");
  });
});

describe("saved layout", () => {
  it("defaults when nothing is saved", () => {
    expect(parseLayout(null, null)).toEqual(DEFAULT_LAYOUT);
  });

  it("keeps the old 'sidebar hidden' choice as a rail on desktops", () => {
    const l = parseLayout(null, "0");
    expect(l.wide.sidebar).toBe("rail");
    expect(l.tall.sidebar).toBe("rail");
  });

  it("merges saved values per shape and ignores malformed ones", () => {
    const l = parseLayout(JSON.stringify({ tall: { dock: 900.4, dockOpen: true }, wide: { sidebar: "huge", dock: -5 }, nonsense: {} }), null);
    expect(l.tall).toEqual({ ...DEFAULT_LAYOUT.tall, dock: 900, dockOpen: true });
    expect(l.wide).toEqual(DEFAULT_LAYOUT.wide);
  });

  it("keeps the terminal's share of the dock within reason", () => {
    const l = parseLayout(JSON.stringify({ wide: { term: 0.3 }, tall: { term: 560 }, short: { term: 0.01 } }), null);
    expect([l.wide.term, l.tall.term, l.short.term]).toEqual([0.3, DEFAULT_LAYOUT.tall.term, DEFAULT_LAYOUT.short.term]);
  });

  it("survives corrupt storage", () => {
    expect(parseLayout("{not json", null)).toEqual(DEFAULT_LAYOUT);
  });
});
