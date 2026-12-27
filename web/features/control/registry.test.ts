import { expect, it } from "vitest";
import { GROUPS, matchingSections } from "./registry";

it("finds settings by the words people use, across labels and descriptions", () => {
  const ids = (query: string) => matchingSections(query).flatMap(({ items }) => items.map(({ id }) => id));
  expect(ids("  DARK   glass ")).toEqual(["appearance"]);
  expect(ids("read only")).toContain("permissions");
  expect(ids("phone pair")).toEqual(["devices"]);
  expect(ids("agents executor")).toEqual(["agents"]);
  expect(ids("appearance executor")).toEqual([]);
  expect(matchingSections("  ")).toEqual(GROUPS);
});

it("only offers settings a view-only device can open, including keyword results", () => {
  const ids = (query: string) => matchingSections(query, false).flatMap(({ items }) => items.map(({ id }) => id));
  expect(ids("")).toEqual(["overview", "usage", "background", "devices", "appearance"]);
  expect(ids("terminal")).toEqual([]);
  expect(ids("theme")).toEqual(["appearance"]);
});
