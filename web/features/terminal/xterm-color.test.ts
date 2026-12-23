import { describe, expect, it } from "vitest";
import { xtermColor } from "@/features/terminal/terminal-panel";

describe("xtermColor", () => {
  it("keeps hex colours", () => {
    expect(xtermColor("#0f1115")).toBe("#0f1115");
  });
  it("turns modern rgb() with alpha into the comma form xterm parses", () => {
    expect(xtermColor("rgb(54 71 212 / 0.2)")).toBe("rgba(54, 71, 212, 0.2)");
    expect(xtermColor(" rgb(156 167 255 / 28%) ")).toBe("rgba(156, 167, 255, 0.28)");
    expect(xtermColor("rgb(1 2 3)")).toBe("rgba(1, 2, 3, 1)");
  });
});
