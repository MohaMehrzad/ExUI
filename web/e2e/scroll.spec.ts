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
  test("the conversation moves under glass without hiding the last reply or a focused control", async ({ page }) => {
    const check = watchConsole(page);
    await page.setViewportSize({ width: 1440, height: 900 });
    await startSession(page, "Floating header and composer");
    const list = scroller(page);
    const copies = list.getByRole("button", { name: "Copy code", exact: true });
    await expect(copies.first()).toBeVisible();
    await idle(page);
    const box = page.getByRole("textbox", { name: "Message Codex" });
    for (let i = 1; i <= 4; i++) {
      const message = `Check the visible reading area ${i}`;
      await box.fill(message);
      await box.press("Enter");
      await expect(list.locator("strong").filter({ hasText: message })).toBeVisible();
      await idle(page);
    }
    const geometry = () => list.evaluate((el) => {
      const rect = (selector: string) => document.querySelector(selector)!.getBoundingClientRect();
      const scroll = el.getBoundingClientRect();
      const content = rect(".transcript");
      const items = el.querySelectorAll("[data-item-key]");
      return {
        above: scroll.top < content.top && scroll.top < rect(".app-header").bottom,
        below: scroll.bottom > rect(".message-box").top,
        atEnd: el.scrollHeight - el.scrollTop - el.clientHeight <= 2,
        unobscured: items[items.length - 1]!.getBoundingClientRect().bottom <= content.bottom + 1,
      };
    });
    const floating = { above: true, below: true, atEnd: true, unobscured: true };
    await expect.poll(geometry).toEqual(floating);
    // Scroll up as a reader would, even if the last reply is still being
    // measured. Prove the button is in the covered area before focusing it.
    const overlap = () => copies.last().evaluate((button) => {
      const boundary = document.querySelector(".message-box")!.getBoundingClientRect().top;
      return button.getBoundingClientRect().top - boundary;
    });
    await wheel(page, (await overlap()) - 8);
    await expect(page.getByRole("button", { name: "Scroll to latest" })).toBeVisible();
    await expect.poll(overlap).toBeGreaterThanOrEqual(0);
    expect(await overlap()).toBeLessThan(20);
    await copies.last().focus();
    await expect.poll(() => copies.last().evaluate((button) => {
      const content = document.querySelector(".transcript")!.getBoundingClientRect();
      const rect = button.getBoundingClientRect();
      return document.activeElement === button && rect.top >= content.top && rect.bottom <= content.bottom + 1;
    })).toBe(true);
    await page.getByRole("button", { name: "Scroll to latest" }).click();
    await expect.poll(geometry).toEqual(floating);
    // Reproduce the virtual list's delayed correction observed on a fast
    // reply. It arrives one frame after the footer and scroll range change.
    const shift = await list.evaluate((el) => new Promise<number>((resolve) => {
      const footer = el.querySelector<HTMLElement>(".transcript-end")!;
      const observer = new ResizeObserver(() => {
        observer.disconnect();
        requestAnimationFrame(() => {
          const top = el.scrollTop;
          el.scrollBy({ top: -216, behavior: "instant" });
          resolve(top - el.scrollTop);
        });
      });
      observer.observe(footer);
      footer.style.paddingBottom = `${parseFloat(getComputedStyle(footer).paddingBottom) + 20}px`;
    }));
    expect(shift).toBeGreaterThan(200);
    await expect.poll(geometry).toEqual(floating);
    // A jump to the start of a long history during that same measurement
    // window must win, including after the scheduled follow-up frame.
    const start = await list.evaluate((el) => new Promise<number>((resolve) => {
      const footer = el.querySelector<HTMLElement>(".transcript-end")!;
      const observer = new ResizeObserver(() => {
        observer.disconnect();
        requestAnimationFrame(() => {
          el.scrollTop = 0;
          requestAnimationFrame(() => requestAnimationFrame(() => resolve(el.scrollTop)));
        });
      });
      observer.observe(footer);
      footer.style.removeProperty("padding-bottom");
    }));
    expect(start).toBeLessThanOrEqual(1);
    await page.getByRole("button", { name: "Scroll to latest" }).click();
    await expect.poll(geometry).toEqual(floating);
    for (const [width, height] of [[390, 844], [320, 568], [844, 390], [768, 1024], [1440, 900]] as const) {
      await page.setViewportSize({ width, height });
      // Wait for all three parts of a rotation (viewport, panel, editor).
      const heights = await list.evaluate(async (el) => {
        const values = [];
        for (let i = 0; i < 6; i++) {
          await new Promise(requestAnimationFrame);
          values.push(el.clientHeight);
        }
        return values;
      });
      expect(heights.at(-1)).toBeGreaterThan(0);
      await expect.poll(async () => (await geometry()).atEnd, { message: `Lost the last reply at ${width} × ${height}` }).toBe(true);
    }
    await page.emulateMedia({ contrast: "more" });
    await expect.poll(geometry).toEqual({ ...floating, above: false, below: false });
    check();
  });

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

  test("a short upward gesture holds the reading position until Scroll to latest", async ({ page }) => {
    const check = watchConsole(page);
    await startSession(page, "Give me a slow answer.");
    const list = scroller(page);
    const offset = () => list.evaluate((el) => el.scrollTop);
    const height = () => list.evaluate((el) => el.scrollHeight);
    const distance = () => list.evaluate((el) => el.scrollHeight - el.clientHeight - el.scrollTop);
    await expect.poll(offset).toBeGreaterThan(180);
    await expect.poll(distance).toBeLessThanOrEqual(2);
    // Stay inside the list's near-bottom threshold. Crossing that threshold
    // because a reply gets taller must not override the reader's gesture.
    await wheel(page, -36);
    await expect.poll(distance, { intervals: [30, 50, 100] }).toBeGreaterThanOrEqual(34);
    const position = await offset();
    const previousHeight = await height();
    await expect.poll(height).toBeGreaterThan(previousHeight + 160);
    expect(Math.abs(await offset() - position)).toBeLessThanOrEqual(2);

    await page.emulateMedia({ reducedMotion: "reduce" });
    await list.evaluate((el) => {
      el.addEventListener("scroll", () => {
        el.dataset.firstGap = String(el.scrollHeight - el.clientHeight - el.scrollTop);
      }, { once: true });
    });
    await page.getByRole("button", { name: "Scroll to latest" }).click();
    // Allow a new line to arrive in the same frame, but no animated traversal.
    await expect.poll(async () => Number(await list.getAttribute("data-first-gap") ?? Infinity)).toBeLessThan(80);
    await expect.poll(distance).toBeLessThanOrEqual(2);
    const resumed = await height();
    await expect.poll(height).toBeGreaterThan(resumed + 160);
    await expect.poll(distance).toBeLessThanOrEqual(2);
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
