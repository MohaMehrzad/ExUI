import { expect, type Page } from "@playwright/test";
import { openHome, signedInTest as test, startSession, watchConsole } from "./helpers";

const draft = (page: Page) => page.getByRole("textbox", { name: "Message Codex" });

test("a late tool check preserves a draft through setup, a failed refresh and recovery", async ({ page }) => {
  const detected = Promise.withResolvers<void>();
  let checks = 0;
  let reloads = 0;
  await page.route("**/api/system/doctor", async (route) => {
    await detected.promise;
    const found = ++checks > 2;
    await route.fulfill({ json: {
      cli: { found },
      checks: found ? [] : [{ id: "cli", ok: false, title: "Codex not found", detail: "Install a tool", fix: "install" }],
    } });
  });
  await page.route("**/api/system/reload-env", (route) => {
    expect(route.request().method()).toBe("POST");
    if (++reloads === 1) return route.fulfill({ status: 503, json: { error: { message: "Mac busy" } } });
    return route.fulfill({ json: { source: "login-shell" } });
  });

  await openHome(page);
  const box = draft(page);
  await box.fill("Keep this draft.");
  detected.resolve();
  await expect(page.getByRole("heading", { name: "Connect an AI tool" })).toBeVisible();
  await expect(box).toBeHidden();
  await expect(page.getByRole("link", { name: /Codex guide/ })).toHaveAttribute("href", /^https:\/\/developers\.openai\.com\/codex\/cli/);
  await expect(page.getByRole("link", { name: /Antigravity guide/ })).toHaveAttribute("href", /^https:\/\/antigravity\.google\/docs\/.+tab=cli/);
  const refresh = page.getByRole("button", { name: "Check connection" });
  await refresh.click();
  await expect(page.getByText(/Couldn’t check your Mac/)).toBeVisible();
  await refresh.click();
  await expect(page.getByText(/still can’t find either tool/)).toBeVisible();
  await refresh.click();
  await expect(box).toBeVisible();
  await expect(box).toHaveValue("Keep this draft.");
  expect(reloads).toEqual(3);
  expect(checks).toEqual(3);
});

async function viewOnly(page: Page) {
  await page.route("**/api/auth/me", async (route) => {
    const response = await route.fetch();
    await route.fulfill({ response, json: { ...await response.json(), remote: true, viewOnly: true, can: ["read", "stop"] } });
  });
}

test("view-only navigation and help offer actions available on that device", async ({ page }) => {
  const check = watchConsole(page);
  await viewOnly(page);
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "Your sessions" })).toBeVisible();
  await expect(page.getByRole("button", { name: /^New session($| in )/ })).toHaveCount(0);
  await expect(draft(page)).toHaveCount(0);
  await page.getByRole("button", { name: "Getting started" }).click();
  await expect(page.getByRole("heading", { name: "Stop work if needed" })).toBeVisible();
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: /^Search/ }).click();
  const search = page.getByPlaceholder("Search sessions…");
  await expect(search).toBeVisible();
  await expect(page.getByRole("option", { name: "New session" })).toHaveCount(0);
  await search.fill("permissions");
  await expect(page.getByRole("option", { name: /^Permissions/ })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await page.getByRole("link", { name: "Open session board" }).click();
  await expect(page.getByRole("heading", { name: "Session board" })).toBeVisible();
  await page.goto("/control?section=permissions");
  await expect(page.getByRole("heading", { name: "View only" })).toBeVisible();
  await expect(page.getByRole("link", { name: "Appearance" })).toBeVisible();
  await expect(page.getByRole("link", { name: "Permissions" })).toHaveCount(0);
  await expect(page.getByText("Applies to", { exact: true })).toHaveCount(0);
  check();
});

test("after switching to view only, a device can still deny a pending request", async ({ page }) => {
  const check = watchConsole(page);
  await startSession(page, "Write a welcome note.");
  await expect(page.getByRole("button", { name: /Allow once/ })).toBeVisible();
  await viewOnly(page);
  await page.setViewportSize({ width: 375, height: 667 });
  await page.reload();
  const deny = page.getByRole("button", { name: /^Deny/ });
  await expect(deny).toBeVisible();
  await expect(draft(page)).toHaveCount(0);
  await expect(page.getByRole("button", { name: /Allow once|More permission options|Send message|Attach images/ })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Stop Codex" })).toBeInViewport();
  await page.getByRole("button", { name: /^Permission mode/ }).click();
  await expect(page.getByRole("menuitem", { name: /^Read-only/ })).toBeVisible();
  await expect(page.getByRole("menuitem", { name: /^Plan mode/ })).toBeVisible();
  await expect(page.getByRole("menuitem")).toHaveCount(2);
  await page.keyboard.press("Escape");
  await deny.click();
  await expect(page.getByRole("textbox", { name: /what to do instead/ })).toHaveCount(0);
  await page.getByRole("button", { name: "Deny", exact: true }).click();
  await expect(page.getByText("ok, skipped")).toBeVisible();
  check();
});

test("a first offline reload has a recovery screen and reconnects without losing the draft", async ({ page }) => {
  await openHome(page);
  const box = draft(page);
  await box.fill("Keep this private draft.");
  await page.evaluate(async () => { await navigator.serviceWorker.ready; });
  await expect.poll(() => page.evaluate(async () => !!(await caches.match("/offline.html")))).toBe(true);
  await page.context().setOffline(true);
  try {
    await page.reload({ waitUntil: "domcontentloaded" });
    await expect(page.getByRole("heading", { name: "Can't reach ExUI on your Mac" })).toBeVisible();
    await expect(page.getByRole("button", { name: "Try now" })).toBeVisible();
    expect(new URL(page.url()).pathname).toBe("/");
  } finally {
    await page.context().setOffline(false);
  }
  await expect(box).toHaveValue("Keep this private draft.", { timeout: 15_000 });
  const cached = await page.evaluate(async () => {
    const keys = await caches.keys();
    return (await Promise.all(keys.map(async (key) => (await (await caches.open(key)).keys()).map((req) => new URL(req.url).pathname)))).flat();
  });
  expect(cached.filter((path) => path.startsWith("/api/"))).toEqual([]);
});

test("the glass renderer follows the writing area through resize and contrast changes", async ({ page }) => {
  const check = watchConsole(page);
  await openHome(page);
  const plane = page.locator(".message-box > .glass-plane");
  const sized = () => plane.evaluate((host) => {
    const canvas = host.querySelector("canvas");
    if (!host.hasAttribute("data-glass-ready") || !canvas?.width || !canvas.height) return false;
    const box = host.getBoundingClientRect();
    const pixels = canvas.getBoundingClientRect();
    const center = canvas.getContext("2d")?.getImageData(canvas.width >> 1, canvas.height >> 1, 1, 1);
    return !!center?.data[3] && pixels.width >= box.width && pixels.height >= box.height &&
      Math.abs(pixels.x + pixels.width / 2 - box.x - box.width / 2) < 2;
  });
  await expect.poll(sized).toBe(true);
  const before = await plane.boundingBox();
  await page.setViewportSize({ width: 340, height: 730 });
  const message = "A long message that spans lines. ".repeat(15);
  await draft(page).fill(message);
  await expect.poll(async () => (await plane.boundingBox())?.width).toBeLessThan(before!.width);
  await expect.poll(async () => (await plane.boundingBox())?.height).toBeGreaterThan(before!.height);
  await expect.poll(sized).toBe(true);
  await page.emulateMedia({ contrast: "more" });
  await expect(plane.locator("canvas")).toHaveCount(0);
  await expect(plane).not.toHaveAttribute("data-glass-ready", "");
  await expect(plane).not.toHaveCSS("background-color", "rgba(0, 0, 0, 0)");
  await page.emulateMedia({ contrast: "no-preference" });
  await expect.poll(sized).toBe(true);
  await expect(draft(page)).toHaveValue(message);
  await expect(draft(page)).toBeFocused();
  check();
});

test("copying a session ID has a selectable fallback when the browser blocks clipboard access", async ({ page }) => {
  const check = watchConsole(page);
  await startSession(page, "What is the plan?");
  const id = new URL(page.url()).searchParams.get("id");
  expect(id).toBeTruthy();
  const actions = page.getByRole("button", { name: "Session actions" });
  const copy = page.getByRole("menuitem", { name: "Copy session ID" });
  await page.evaluate(() => Object.defineProperty(navigator, "clipboard", {
    configurable: true, value: { writeText: () => Promise.reject(new DOMException("Permission denied", "NotAllowedError")) },
  }));
  await actions.click();
  await copy.click();
  const manual = page.getByRole("dialog", { name: "Copy manually" });
  const field = manual.getByRole("textbox", { name: "Session ID" });
  await expect(field).toHaveValue(id!);
  await field.focus();
  await expect.poll(() => field.evaluate((el: HTMLTextAreaElement) => el.value.slice(el.selectionStart, el.selectionEnd))).toBe(id);
  await manual.getByRole("button", { name: "Done" }).click();
  await expect(manual).toBeHidden();
  await page.evaluate(() => Object.defineProperty(navigator, "clipboard", {
    configurable: true, value: { writeText: async (value: string) => { document.body.dataset.copied = value; } },
  }));
  await actions.click();
  await copy.click();
  await expect(page.getByText("Session ID copied")).toBeVisible();
  await expect(page.locator("body")).toHaveAttribute("data-copied", id!);
  check();
});
