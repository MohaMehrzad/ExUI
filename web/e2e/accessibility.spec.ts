import { expect, type Page } from "@playwright/test";
import { openHome, signedInTest as test, startSession, watchConsole } from "./helpers";

// Guarantees that are easy to lose quietly: every control has a name, and the system's
// accessibility settings switch the glass and the motion off.

/** Visible buttons, links, tabs and menu items without an accessible name. */
async function unnamedControls(page: Page): Promise<string[]> {
  return page.evaluate(() =>
    [...document.querySelectorAll<HTMLElement>('button, a[href], [role="button"], [role="tab"], [role="link"], [role="menuitem"], [role="separator"][tabindex]')]
      .filter((el) => el.getClientRects().length > 0)
      .filter((el) => {
        const labelledBy = (el.getAttribute("aria-labelledby") ?? "")
          .split(/\s+/)
          .map((id) => document.getElementById(id)?.textContent ?? "")
          .join(" ");
        const name = el.getAttribute("aria-label") || labelledBy || el.getAttribute("title") || el.textContent || [...el.querySelectorAll("img[alt]")].map((i) => (i as HTMLImageElement).alt).join(" ");
        return !name.trim();
      })
      .map((el) => el.outerHTML.slice(0, 160)),
  );
}

test.describe("accessibility", () => {
  test("every control on the main screens has a name", async ({ page }) => {
    const check = watchConsole(page);
    await openHome(page);
    expect(await unnamedControls(page), "home").toEqual([]);
    await startSession(page, "please write a file");
    await expect(page.getByRole("button", { name: /^Allow/ }).first()).toBeVisible();
    expect(await unnamedControls(page), "session waiting for permission").toEqual([]);
    await page.getByRole("button", { name: /^Allow/ }).first().click();
    await expect(page.getByText("I created")).toBeVisible();
    await page.getByRole("button", { name: "Open in terminal" }).click();
    await expect(page.locator(".xterm-rows")).toContainText("fake codex");
    expect(await unnamedControls(page), "session with the panel and the terminal").toEqual([]);
    await page.getByRole("button", { name: "Close terminal" }).click();
    for (const section of ["permissions", "appearance", "devices", "models"]) {
      await page.goto(`/control?section=${section}`);
      await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
      expect(await unnamedControls(page), section).toEqual([]);
    }
    check();
  });

  test("more contrast turns the glass solid; reduced motion stills the signal", async ({ page }) => {
    const check = watchConsole(page);
    await page.emulateMedia({ contrast: "more", reducedMotion: "reduce" });
    await openHome(page);
    const css = (name: string) => page.evaluate((n) => getComputedStyle(document.documentElement).getPropertyValue(n).trim(), name);
    expect(await css("--float-filter")).toBe("none");
    expect(await css("--pane-bg")).toBe(await css("--pane-solid"));
    await startSession(page, "be slow please");
    const edge = page.locator(".signal-edge");
    await expect(edge).toHaveAttribute("data-signal", "working");
    expect(await edge.evaluate((el) => getComputedStyle(el).animationName)).toBe("none");
    await page.getByRole("button", { name: "Stop Codex" }).click();
    await expect(edge).not.toHaveAttribute("data-signal", "working");
    check();
  });
});
