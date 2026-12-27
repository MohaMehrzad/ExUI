import { expect, test as unauthenticated, type Page } from "@playwright/test";
import { mkdtempSync, symlinkSync } from "node:fs";
import { join } from "node:path";
import { openHome, project, root, signIn, signedInTest as test, startSession, watchConsole } from "./helpers";

const draft = (page: Page) => page.getByRole("textbox", { name: "Message Codex" });

unauthenticated("the offline worker starts on the signed-in page after a one-time link", async ({ page }) => {
  await page.addInitScript(() => {
    const worker = navigator.serviceWorker;
    const register = worker.register.bind(worker);
    worker.register = (...args) => {
      if (!sessionStorage.getItem("first-worker-page")) sessionStorage.setItem("first-worker-page", location.pathname);
      return register(...args);
    };
  });
  await signIn(page);
  await expect.poll(() => page.evaluate(() => sessionStorage.getItem("first-worker-page"))).toBe("/");
  await expect.poll(() => page.evaluate(() => navigator.serviceWorker.controller?.state)).toBe("activated");
  await expect.poll(() => page.evaluate(async () => !!(await caches.match("/offline.html")))).toBe(true);
});

unauthenticated("a fresh link signs in from the existing device form in the same tab", async ({ page }) => {
  await page.goto("/login");
  const name = page.getByRole("textbox", { name: "Device name" });
  const getCode = page.getByRole("button", { name: "Get a sign-in code" });
  await name.fill("   ");
  await expect(getCode).toBeDisabled();
  await name.fill("🙂".repeat(21));
  await expect(getCode).toBeDisabled();
  await name.fill("🙂".repeat(20));
  await expect(getCode).toBeEnabled();
  let exchanges = 0;
  page.on("request", (request) => {
    if (new URL(request.url()).pathname === "/api/auth/exchange") exchanges++;
  });
  await signIn(page);
  expect(exchanges).toBe(1);
  expect(new URL(page.url()).hash).toBe("");
});

test("a temporary connection error can be retried without requesting another code", async ({ page }) => {
  await page.route("**/api/auth/me", (route) => route.fulfill({
    status: 503, json: { error: { message: "Unavailable" } },
  }), { times: 1 });
  await page.goto("/login");
  await page.getByRole("button", { name: "Try again" }).click();
  await expect(page).toHaveURL(/\/$/);
  await expect(draft(page)).toBeVisible();
});

test("a first-time user can start with an example, choose a folder and cancel without losing text", async ({ page }) => {
  const check = watchConsole(page);
  await page.route("**/api/workspaces", (route) => route.request().method() === "GET"
    ? route.fulfill({ json: [] }) : route.continue());
  await openHome(page);
  const choose = page.getByRole("button", { name: "Choose folder" });
  await expect(choose).toBeVisible();
  await expect(page.getByRole("button", { name: /^Permission mode/ })).toHaveCount(0);
  const guide = page.getByRole("button", { name: "Getting started" });
  await guide.press("Enter");
  await page.getByRole("button", { name: "Keyboard shortcuts" }).press("Enter");
  await expect(page.getByRole("dialog", { name: "Keyboard shortcuts" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(guide).toBeFocused();

  await page.getByRole("button", { name: "Plan a change" }).click();
  const box = draft(page);
  await expect(box).toBeFocused();
  await expect(box).toHaveValue(/^Help me plan/);
  const example = await box.inputValue();
  await box.press("Enter");
  await expect(page.getByRole("dialog", { name: "Choose a folder" })).toBeVisible();
  await page.getByRole("button", { name: "Cancel" }).click();
  await expect(box).toHaveValue(example);
  await expect(box).toBeFocused();
  check();
});

test("a folder opened from the menu returns to its trigger without leaving controls inert", async ({ page }) => {
  const check = watchConsole(page);
  await page.goto("/?cwd=" + encodeURIComponent(project()));
  const folder = page.getByRole("button", { name: /^Folder:/ });
  for (const keyboard of [false, true]) {
    await draft(page).focus();
    if (keyboard) await folder.press("Enter");
    else await folder.click();
    const browse = page.getByRole("menuitem", { name: /Browse/ });
    if (keyboard) await browse.press("Enter");
    else await browse.click();
    const dialog = page.getByRole("dialog", { name: "Choose a folder" });
    await expect(dialog).toBeVisible();
    await expect(dialog.locator(":focus")).toHaveCount(1);
    await page.keyboard.press("Escape");
    await expect(folder).toBeFocused();
    await expect(page.locator("[inert]")).toHaveCount(0);
  }
  check();
});

test("holding Enter edits only, and both single and comparison launches confirm the resolved folder", async ({ page }) => {
  const check = watchConsole(page);
  const dir = mkdtempSync(join(process.env.EXUI_E2E_DIR!, "trust-"));
  const alias = dir + "-alias";
  symlinkSync(dir, alias, "dir");
  const posts: string[] = [];
  page.on("request", (request) => {
    const path = new URL(request.url()).pathname;
    if (request.method() === "POST" && ["/api/workspaces", "/api/sessions", "/api/attempts"].includes(path)) posts.push(path);
  });
  await page.goto("/?cwd=" + encodeURIComponent(alias));
  const box = draft(page);
  await page.getByRole("button", { name: "Explain the project" }).focus();
  await page.keyboard.down("Enter");
  await page.keyboard.down("Enter");
  await page.keyboard.up("Enter");
  await expect(box).toBeFocused();
  await expect(box).toHaveValue(/^Explain what/);
  expect(posts).toEqual([]);
  const example = await box.inputValue();
  for (const comparison of [false, true]) {
    if (comparison) {
      await page.getByRole("button", { name: /^Compare solutions/ }).click();
      await page.getByRole("menuitem", { name: /^2 ways/ }).click();
    }
    await box.press("Enter");
    const prompt = page.getByRole("dialog").filter({ has: page.getByRole("button", { name: "Trust and start" }) });
    await expect(prompt).toContainText(dir);
    await expect(prompt).not.toContainText(alias);
    await page.keyboard.press("Escape");
    await expect(box).toHaveValue(example);
    await expect(box).toBeFocused();
  }
  expect(posts).toEqual(["/api/workspaces", "/api/workspaces"]);
  check();
});

test("a long folder path can be inspected with the keyboard at double text size before granting trust", async ({ page }) => {
  const check = watchConsole(page);
  const dir = mkdtempSync(join(process.env.EXUI_E2E_DIR!, "review-the-full-path-".repeat(5)));
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto("/?cwd=" + encodeURIComponent(dir));
  await page.evaluate(() => { document.documentElement.style.fontSize = "32px"; });
  const box = draft(page);
  await box.fill("Explain this folder");
  const send = page.getByRole("button", { name: "Send message" });
  await send.click();
  const dialog = page.getByRole("dialog", { name: "Trust this folder?" });
  const folder = dialog.getByRole("group", { name: "Folder to trust" });
  const path = folder.getByText(dir, { exact: true });
  await expect(path).toBeVisible();
  await expect(dialog.getByRole("button", { name: "Close" })).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(folder).toBeFocused();
  expect(await path.evaluate((el) => el.scrollHeight - el.clientHeight)).toBeLessThanOrEqual(1);
  await page.keyboard.press("End");
  await expect(dialog.getByRole("button", { name: "Trust and start" })).toBeInViewport();
  await page.keyboard.press("Escape");
  await expect(send).toBeFocused();
  await expect(box).toHaveValue("Explain this folder");
  check();
});

test("approval details and the denial form return keyboard focus to the original action", async ({ page }) => {
  const check = watchConsole(page);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await startSession(page, "Write a welcome note for the project.");
  const more = page.getByRole("button", { name: "More permission options" });
  await expect(more).toBeVisible();
  const running = page.getByRole("button", { name: /Write fake-output.txt.*In progress/ });
  await expect(running).toBeVisible();
  expect(await running.evaluate((el) => getComputedStyle(el).transitionProperty)).toBe("none");
  await more.press("Enter");
  await expect(page.getByRole("dialog", { name: "More permission options" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(more).toBeFocused();
  await more.press("Enter");
  await page.getByRole("button", { name: "Back", exact: true }).press("Enter");
  await expect(more).toBeFocused();
  const deny = page.getByRole("button", { name: /^Deny/ });
  await deny.press("Enter");
  await expect(page.getByRole("textbox", { name: /what to do instead/ })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(deny).toBeFocused();
  check();
});

test("navigating with a slash command cannot discard text after the caret or attachments", async ({ page }) => {
  const check = watchConsole(page);
  await page.goto("/?cwd=" + encodeURIComponent(project()));
  const box = draft(page);
  for (const suffix of [" keep this note", ""]) {
    if (!suffix) {
      await page.locator('input[type="file"]').first().setInputFiles(join(root, "web/public/icon-192.png"));
      await expect(page.getByAltText("Attachment 1")).toBeVisible();
    }
    await box.fill(suffix);
    await box.evaluate((el: HTMLTextAreaElement) => el.setSelectionRange(0, 0));
    await box.pressSequentially("/usage");
    await expect(page.getByRole("listbox", { name: "Commands" })).toBeVisible();
    await box.press("Enter");
    await expect(page.getByText(/Use this command on its own/)).toBeVisible();
    await expect(box).toHaveValue("/usage" + suffix);
    if (!suffix) await expect(page.getByAltText("Attachment 1")).toBeVisible();
  }
  check();
});

test("search, theme and the opaque fallback work across tabs and with storage unavailable", async ({ page }) => {
  const check = watchConsole(page);
  await page.goto("/control?section=appearance");
  const search = page.getByPlaceholder("Find a setting");
  await search.fill("glass");
  await expect(page.getByRole("link", { name: "Appearance" })).toBeVisible();
  await expect(page.getByRole("link", { name: "Permissions" })).toHaveCount(0);
  await search.fill("");
  await expect(page.getByRole("link", { name: "Permissions" })).toBeVisible();
  const toggle = page.getByRole("switch").first();
  await toggle.focus();
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Tab");
  await expect(toggle).toBeFocused();
  expect(await toggle.evaluate((el) => getComputedStyle(el).outlineStyle)).toBe("solid");

  const other = await page.context().newPage();
  await other.goto("/control?section=appearance");
  await other.getByRole("radio", { name: "Dark" }).click();
  await expect(page.getByRole("radio", { name: "Dark" })).toBeChecked();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  await other.close();
  await expect(page.locator(".segments[data-glass-ready] > canvas").first()).toBeVisible();
  await page.evaluate(() => { Storage.prototype.setItem = () => { throw new DOMException("Full", "QuotaExceededError"); }; });
  await page.getByRole("radio", { name: "Light" }).click();
  await page.getByRole("radio", { name: "Solid" }).click();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  await expect(page.locator("html")).toHaveAttribute("data-glass", "solid");
  await expect(page.locator("[data-glass-ready], [data-glass-host] > canvas")).toHaveCount(0);
  await expect(page.getByRole("radio", { name: "Solid" })).toBeChecked();
  await page.getByRole("radio", { name: "Auto", exact: true }).click();
  await expect(page.locator(".segments[data-glass-ready] > canvas").first()).toBeVisible();
  check();
});

test("the next device cannot inherit the first device's approval focus", async ({ page }) => {
  const check = watchConsole(page);
  const requests = ["Tablet", "Laptop"].map((deviceName, index) => ({
    deviceName, code: index === 0 ? "012345" : "654321", userAgent: "test", remote: false, ageSeconds: 0,
  }));
  let codes = requests;
  let approvals = 0;
  await page.route("**/api/auth/codes", (route) => route.fulfill({ json: codes }));
  await page.route("**/api/auth/approve", (route) => {
    approvals++;
    return route.fulfill({ json: {} });
  });
  await openHome(page);
  const request = page.getByRole("alertdialog", { name: "Device sign-in request" });
  const approve = request.getByRole("button", { name: "Approve" });
  await expect(request).toContainText("Tablet");
  await approve.focus();
  codes = requests.slice(1);
  await expect(request).toContainText("Laptop");
  await expect(approve).not.toBeFocused();
  await page.keyboard.press("Enter");
  await request.getByRole("button", { name: "Ignore" }).click();
  await expect(request).toHaveCount(0);
  expect(approvals).toBe(0);
  check();
});
