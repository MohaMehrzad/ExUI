import { expect, type Page, type WebSocketRoute } from "@playwright/test";
import { openHome, signedInTest as test, startSession, watchConsole } from "./helpers";

const usageBar = (page: Page) => page.getByRole("region", { name: "Codex usage" });

async function capture(page: Page, name: string) {
  if (process.env.EXUI_SHOTS_DIR) await page.screenshot({ path: process.env.EXUI_SHOTS_DIR + "/" + name + ".png" });
}

async function checkBar(page: Page) {
  const bar = usageBar(page);
  await expect(bar).toBeInViewport({ ratio: 1 });
  for (const label of ["5h", "42% used", "58% left", "Est. limit", "Weekly", "35% used", "65% left", "Resets first"]) {
    await expect(bar).toContainText(label, { useInnerText: true });
  }
  await expect.poll(() => bar.evaluate((el) => {
    const { top } = el.getBoundingClientRect();
    return {
      nearTop: top >= 0 && top <= 1,
      overflow: [el, ...el.querySelectorAll("*")].some((child) =>
        child.clientWidth > 1 && child.scrollWidth > child.clientWidth + 1),
    };
  })).toEqual({ nearTop: true, overflow: false });
}

test("both Codex windows stay visible across chat, rotation and settings scroll", async ({ page }) => {
  const check = watchConsole(page);
  await openHome(page);
  await checkBar(page);
  await startSession(page, "hello from the usage bar test");
  await expect(page.getByText("You said:")).toBeVisible();
  await capture(page, "usage-chat");
  for (const width of [1360, 1440, 2000]) {
    await page.setViewportSize({ width, height: 900 });
    await checkBar(page);
    const title = (await page.locator(".session-identity").boundingBox())!;
    const meters = (await usageBar(page).locator(".liquid").boundingBox())!;
    const tools = (await page.getByRole("group", { name: "Session tools" }).boundingBox())!;
    expect(title.x + title.width).toBeLessThanOrEqual(meters.x);
    expect(meters.x + meters.width).toBeLessThanOrEqual(tools.x);
    expect(Math.abs(meters.y + meters.height / 2 - tools.y - tools.height / 2)).toBeLessThan(2);
  }
  for (const viewport of [{ width: 844, height: 390 }, { width: 320, height: 670 }]) {
    await page.setViewportSize(viewport);
    await checkBar(page);
    await capture(page, "usage-" + viewport.width);
    await expect(page.getByRole("textbox", { name: "Message Codex" })).toBeInViewport();
  }
  await page.goto("/control?section=models");
  const instructions = page.getByRole("textbox", { name: "Developer instructions" });
  await instructions.scrollIntoViewIfNeeded();
  await expect(instructions).toBeInViewport();
  await checkBar(page);
  check();
});

test.describe("local plan timing", () => {
  test.use({ timezoneId: "America/Los_Angeles", locale: "en-US" });

  test("the short limit crosses midnight, while the weekly reset wins", async ({ page }) => {
    const check = watchConsole(page);
    // Friday at 23:30 Pacific. Two hours into a five-hour window at 50% used.
    const now = Date.parse("2026-12-19T07:30:00Z");
    await page.clock.setFixedTime(now);
    await page.route("**/api/control/usage", (route) => route.fulfill({ json: {
      observedAt: now,
      rate_limits_available: true,
      rate_limits: {
        primary: { utilization: 50, windowDurationMins: 300, resets_at: now / 1000 + 3 * 3600 },
        secondary: { utilization: 35, windowDurationMins: 10080, resets_at: now / 1000 + 48 * 3600 },
      },
    } }));
    await openHome(page);
    const bar = usageBar(page);
    const short = bar.getByRole("button", { name: /5h/ });
    await expect(short).toContainText(/Est\. limit.*Sat.*\b0?1:30/is, { useInnerText: true });
    await expect(bar.getByRole("button", { name: /Weekly/ })).toContainText(/Resets first.*Sun.*(?:11|23):30/is, { useInnerText: true });
    await short.click();
    const details = page.getByRole("dialog", { name: "5h usage details" });
    await expect(details).toContainText(/Resets Sat.*\b0?2:30/is);
    await capture(page, "usage-details");
    await details.getByRole("button", { name: "Close usage details" }).click();
    await expect(details).toBeHidden();
    check();
  });
});

test("a live usage update and subsequent refresh keep Control Center in sync", async ({ page }) => {
  const check = watchConsole(page);
  let stream!: WebSocketRoute;
  await page.routeWebSocket("**/api/ws", (socket) => {
    stream = socket;
    socket.onMessage((message) => {
      if (JSON.parse(String(message)).type === "ping") socket.send(JSON.stringify({ type: "pong" }));
    });
  });
  const now = Date.now();
  const reading = (utilization: number, observedAt: number) => ({
    observedAt,
    rate_limits_available: true,
    rate_limits: {
      primary: { utilization, windowDurationMins: 300, resets_at: Math.floor(now / 1000) + 3600 },
      secondary: null,
    },
  });
  let response = reading(61, now - 3000);
  await page.route("**/api/control/usage", (route) => route.fulfill({ json: response }));
  await page.goto("/control?section=usage");
  const bar = usageBar(page);
  const detail = page.getByRole("main").getByRole("meter", { name: "5-hour limit" });
  await expect(bar).toContainText("61% used");
  await expect(detail).toHaveAttribute("aria-valuenow", "61");
  await expect.poll(() => !!stream).toBe(true);
  // Hold an older HTTP reading until a newer push has rendered in both views.
  const refresh = bar.getByRole("button", { name: "Refresh usage" });
  let release!: () => void;
  const gate = new Promise<void>((resolve) => { release = resolve; });
  await page.route("**/api/control/usage", async (route) => {
    await gate;
    await route.fulfill({ json: reading(62, now - 2500) });
  }, { times: 1 });
  await refresh.click();
  await expect(refresh).toBeDisabled();
  stream.send(JSON.stringify({ type: "usage", usage: reading(67, now - 2000) }));
  try {
    await expect(bar).toContainText("33% left");
    await expect(detail).toHaveAttribute("aria-valuenow", "67");
  } finally {
    release();
  }
  await expect(refresh).toBeEnabled();
  await expect(detail).toHaveAttribute("aria-valuenow", "67");
  response = reading(71, now - 1000);
  await refresh.click();
  await expect(bar).toContainText("29% left");
  await expect(detail).toHaveAttribute("aria-valuenow", "71");
  response = reading(73, now);
  await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange", { bubbles: true })));
  await expect(bar).toContainText("27% left");
  await expect(detail).toHaveAttribute("aria-valuenow", "73");
  check();
});

test("a single weekly limit survives polling, expires and recovers without a made-up allowance", async ({ page }) => {
  const check = watchConsole(page);
  const start = Date.parse("2026-12-19T07:30:00Z");
  await page.clock.install({ time: start });
  await page.emulateMedia({ colorScheme: "dark" });
  const reading = (utilization: number, observedAt: number, reset: number) => ({
    observedAt,
    rate_limits_available: true,
    rate_limits: {
      primary: { utilization, windowDurationMins: 10080, resets_at: reset / 1000 },
      secondary: null,
    },
  });
  const reset = start + 45_000;
  let response: object = reading(78, start, reset);
  await page.route("**/api/control/usage", (route) => route.fulfill({ json: response }));
  await openHome(page);
  const bar = usageBar(page);
  await expect(bar).toContainText("Weekly");
  await expect(bar).toContainText("22% left");
  await expect(bar).not.toContainText("5h");
  await capture(page, "usage-weekly");
  response = reading(79, start + 31_000, reset);
  await page.clock.fastForward(30_100);
  await expect(bar).toContainText("21% left");
  await expect(bar.getByRole("button", { name: "Refresh usage" })).toBeEnabled();
  response = { refreshFailed: true, observedAt: start + 46_000, rate_limits_available: false };
  await page.clock.fastForward(15_000);
  await expect(bar).toContainText("Couldn’t refresh usage");
  await expect(bar).not.toContainText("% left");
  response = reading(0, start + 47_000, start + 47_000 + 7 * 86400000);
  await bar.getByRole("button", { name: "Refresh usage" }).click();
  await expect(bar).toContainText("100% left");
  await expect(bar).not.toContainText("Est. limit");
  check();
});
