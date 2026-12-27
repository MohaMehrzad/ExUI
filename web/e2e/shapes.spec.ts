import { expect, type Locator, type Page } from "@playwright/test";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { openHome, signedInTest as test, startSession, watchConsole } from "./helpers";

// Runs on every screen shape (see the projects in playwright.config.ts) in both themes: nothing scrolls
// sideways, what you act on is fully on screen, and the console stays clean. Screenshots go to
// EXUI_SHOTS_DIR (default: the e2e sandbox) to compare before and after a UI change.

function shotsDir() {
  const dir = process.env.EXUI_SHOTS_DIR ?? join(process.env.EXUI_E2E_DIR!, "shots");
  mkdirSync(dir, { recursive: true });
  return dir;
}

async function expectNoSidewaysScroll(page: Page) {
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  expect(overflow, "the page scrolls sideways").toBeLessThanOrEqual(0);
}

async function expectFullyOnScreen(page: Page, target: Locator, what: string) {
  await expect(target).toBeVisible();
  const box = (await target.boundingBox())!;
  const viewport = page.viewportSize()!;
  expect(box.y, `${what} starts above the screen`).toBeGreaterThanOrEqual(0);
  expect(box.y + box.height, `${what} ends below the screen`).toBeLessThanOrEqual(viewport.height + 1);
  // Inside the screen isn't enough: a scroll box can clip it, or something can cover it.
  const reachable = await target.evaluate((el) => {
    const r = el.getBoundingClientRect();
    const top = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
    return !!top && el.contains(top);
  });
  expect(reachable, `${what} is clipped or covered`).toBe(true);
}

for (const colorScheme of ["light", "dark"] as const) {
  test.describe(`${colorScheme} theme`, () => {
    test.use({ colorScheme });
    const shot = (page: Page, name: string) =>
      page.screenshot({ path: join(shotsDir(), `${test.info().project.name}-${colorScheme}-${name}.png`) });

    test("home", async ({ page }) => {
      const check = watchConsole(page);
      await openHome(page);
      await expectFullyOnScreen(page, page.getByRole("textbox", { name: "Message Codex" }), "the composer");
      await expectNoSidewaysScroll(page);
      await shot(page, "home");
      check();
    });

    test("session waiting for permission", async ({ page }) => {
      const check = watchConsole(page);
      await openHome(page);
      await startSession(page, "please write a file");
      // The card can arrive before the transcript rows: wait for the prompt in the transcript itself.
      await expect(page.locator("[data-index]").filter({ hasText: "please write a file" }).first()).toBeVisible();
      await expectFullyOnScreen(page, page.getByRole("button", { name: /^Allow/ }).first(), "the Allow button");
      await expectFullyOnScreen(page, page.getByRole("textbox", { name: "Message Codex" }), "the composer");
      await expectNoSidewaysScroll(page);
      const chat = page.locator(".session-chat");
      await expect.poll(() => chat.evaluate((el) =>
        Math.abs(el.clientHeight - el.parentElement!.clientHeight),
      ), { message: "the chat should use the entire height of its pane" }).toBeLessThanOrEqual(1);
      await shot(page, "permission");
      check();
    });

    test("control center", async ({ page }) => {
      const check = watchConsole(page);
      await openHome(page);
      await page.goto("/control?section=permissions");
      await expect(page.getByRole("heading", { name: "Permissions" })).toBeVisible();
      await expectNoSidewaysScroll(page);
      await shot(page, "control");
      check();
    });
  });
}
