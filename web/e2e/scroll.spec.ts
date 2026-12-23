import { expect, type Page } from "@playwright/test";
import { openHome, signedInTest as test, startSession, watchConsole } from "./helpers";

// Once you scroll to the end of the transcript it stays there while Codex writes (the last
// message grows in place); scrolling up stays where you put it.

const scroller = (page: Page) => page.locator('section[aria-label="Conversation"] [data-virtuoso-scroller]');

/** Distance from the bottom, or the scroll position, sampled every 100 ms for `ms`. */
async function sample(page: Page, ms: number, what: "distance" | "top"): Promise<number[]> {
  return scroller(page).evaluate(
    async (el, { ms, what }) => {
      const out: number[] = [];
      const end = Date.now() + ms;
      while (Date.now() < end) {
        out.push(Math.round(what === "distance" ? el.scrollHeight - el.clientHeight - el.scrollTop : el.scrollTop));
        await new Promise((r) => setTimeout(r, 100));
      }
      return out;
    },
    { ms, what },
  );
}

async function wheel(page: Page, dy: number, times = 1) {
  const box = (await scroller(page).boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  for (let i = 0; i < times; i++) await page.mouse.wheel(0, dy);
}

const idle = (page: Page) => expect(page.getByRole("button", { name: "Stop Codex" })).toHaveCount(0);

test.describe("transcript scrolling", () => {
  test("follows Codex's answer to the end, and stays put when you scroll up", async ({ page }) => {
    const check = watchConsole(page);
    await openHome(page);
    await startSession(page, "be slow please");
    await expect(page.getByText("Line 10 of a deliberately slow answer.")).toBeVisible();

    // Up a little, then back down to the end: from then on it follows the growing answer.
    await wheel(page, -600);
    await page.waitForTimeout(300);
    await wheel(page, 800, 30);
    // Let the wheel's own smooth-scroll animation finish (it steers toward the end it started with).
    await page.waitForTimeout(1200);
    const follow = await sample(page, 2500, "distance");
    expect(Math.max(...follow), `fell behind the end: ${follow.join(",")}`).toBeLessThanOrEqual(10);

    // Up again: the view stays where you left it while the answer keeps growing below.
    await wheel(page, -600);
    await page.waitForTimeout(300);
    const top = await sample(page, 1500, "top");
    expect(Math.max(...top) - Math.min(...top), `moved by itself: ${top.join(",")}`).toBeLessThanOrEqual(2);

    await page.getByRole("button", { name: "Stop Codex" }).click();
    check();
  });

  test("stays at the end of a finished conversation", async ({ page }) => {
    const check = watchConsole(page);
    await openHome(page);
    await startSession(page, "first message for scrolling");
    const box = page.getByRole("textbox", { name: "Message Codex" });
    // The stop button can still be absent before a submitted turn starts.
    // Wait for each answer to appear before checking that streaming finished.
    const replies = page.getByRole("region", { name: "Conversation" }).locator("strong");
    await expect(replies.filter({ hasText: "first message for scrolling" })).toBeVisible();
    for (let i = 2; i <= 6; i++) {
      await idle(page);
      const message = `message number ${i} for scrolling`;
      await box.fill(message);
      await box.press("Enter");
      await expect(replies.filter({ hasText: message })).toBeVisible();
    }
    await idle(page);
    await page.reload();
    await expect(page.getByText("message number 6 for scrolling").first()).toBeVisible();
    await scroller(page).evaluate((el) => (el.scrollTop = 0));
    await page.waitForTimeout(400);
    await wheel(page, 800, 30);
    const d = await sample(page, 2000, "distance");
    expect(Math.max(...d.slice(3)), `drifted away from the end: ${d.join(",")}`).toBeLessThanOrEqual(10);
    check();
  });
});
