import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { createRef } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { KEY_STEP, Splitter, keyMove, sizeAfterMove } from "@/components/layout/splitter";

afterEach(cleanup);

describe("splitter maths", () => {
  it("moving toward a panel on the right shrinks it, away grows it", () => {
    expect(sizeAfterMove(400, -50, "after", 200, 800)).toBe(450);
    expect(sizeAfterMove(400, 50, "after", 200, 800)).toBe(350);
    expect(sizeAfterMove(400, 50, "before", 200, 800)).toBe(450);
  });

  it("never leaves the limits", () => {
    expect(sizeAfterMove(400, -1000, "after", 200, 800)).toBe(800);
    expect(sizeAfterMove(400, 1000, "after", 200, 800)).toBe(200);
    // A container smaller than the minimum: the minimum wins.
    expect(sizeAfterMove(400, 0, "after", 200, 100)).toBe(200);
  });

  it("only the arrow keys of its own axis move it", () => {
    expect(keyMove("ArrowLeft", false, "vertical")).toBe(-KEY_STEP);
    expect(keyMove("ArrowRight", true, "vertical")).toBe(KEY_STEP * 4);
    expect(keyMove("ArrowUp", false, "vertical")).toBeNull();
    expect(keyMove("ArrowUp", false, "horizontal")).toBe(-KEY_STEP);
    expect(keyMove("ArrowLeft", false, "horizontal")).toBeNull();
  });
});

describe("Splitter", () => {
  const setup = (props: Partial<Parameters<typeof Splitter>[0]> = {}) => {
    const onResize = vi.fn();
    const target = createRef<HTMLDivElement>();
    render(
      <div ref={target}>
        <Splitter orientation="vertical" label="Resize side panel" size={400} min={240} max={700} panel="after" target={target} cssVar="--dock-size" onResize={onResize} defaultSize={380} {...props} />
      </div>,
    );
    return { onResize, target, sep: screen.getByRole("separator", { name: "Resize side panel" }) };
  };

  it("exposes its value to assistive tech", () => {
    const { sep } = setup();
    const attrs = Object.fromEntries(["aria-orientation", "aria-valuenow", "aria-valuemin", "aria-valuemax"].map((a) => [a, sep.getAttribute(a)]));
    expect(attrs).toEqual({ "aria-orientation": "vertical", "aria-valuenow": "400", "aria-valuemin": "240", "aria-valuemax": "700" });
  });

  it("resizes with the keyboard", () => {
    const { sep, onResize, target } = setup();
    fireEvent.keyDown(sep, { key: "ArrowLeft" });
    expect(onResize).toHaveBeenLastCalledWith(416);
    expect(target.current!.style.getPropertyValue("--dock-size")).toBe("416px");
    fireEvent.keyDown(sep, { key: "End" });
    expect(onResize).toHaveBeenLastCalledWith(700);
    fireEvent.keyDown(sep, { key: "Home" });
    expect(onResize).toHaveBeenLastCalledWith(240);
  });

  it("Enter collapses to the minimum; double-click restores the default", () => {
    const { sep, onResize } = setup();
    fireEvent.keyDown(sep, { key: "Enter" });
    expect(onResize).toHaveBeenLastCalledWith(240);
    fireEvent.doubleClick(sep);
    expect(onResize).toHaveBeenLastCalledWith(380);
  });
});
