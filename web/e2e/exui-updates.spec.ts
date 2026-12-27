import { expect, type Page } from "@playwright/test";
import { signedInTest as test, watchConsole } from "./helpers";

const initial = {
  currentVersion: "1.2.3",
  checkedAt: Date.now(),
  channel: "local",
  status: "current",
  detail: null as string | null,
  availableVersion: null as string | null,
  enabled: true,
};
const panel = (page: Page) => page.locator("section").filter({ has: page.getByRole("heading", { name: "ExUI updates" }) });

async function checkLayout(page: Page, name: string) {
  const controls = panel(page);
  await controls.scrollIntoViewIfNeeded();
  await expect.poll(() => controls.evaluate((el) => [el, ...el.querySelectorAll("*")].every(
    (node) => node.clientWidth < 2 || node.scrollWidth <= node.clientWidth + 1,
  ))).toBe(true);
  if (process.env.EXUI_SHOTS_DIR) await controls.screenshot({ path: process.env.EXUI_SHOTS_DIR + "/updates-" + name + ".png" });
}

test("check without installing, opt in, and follow a rollback without updating Codex", async ({ page }) => {
  const check = watchConsole(page);
  const actions: unknown[] = [];
  let state = initial;
  await page.route("**/api/control/updates", async (route) => {
    if (route.request().method() === "POST") {
      const body = route.request().postDataJSON();
      actions.push(body);
      if (body.action === "configure") state = { ...state, enabled: body.enabled, availableVersion: null, status: body.enabled ? "checking" : "disabled" };
      if (body.action === "check") state = { ...state, status: "checking" };
    }
    await route.fulfill({ json: state });
  });
  await page.route("**/api/control/cli/update", async (route) => {
    actions.push("unexpected CLI update");
    await route.abort();
  });
  await page.goto("/control?section=advanced");
  const controls = panel(page);
  const toggle = controls.getByRole("switch", { name: "Automatic ExUI updates" });
  const button = controls.getByRole("button", { name: "Check for updates" });
  await expect(controls).toContainText("Up to date");
  await expect(controls).toContainText("Local releases on this Mac");
  await expect(page.getByRole("button", { name: "Update Codex" })).toBeVisible();
  await expect(toggle).toBeChecked();
  await checkLayout(page, "desktop");

  await button.focus();
  await page.keyboard.press("Tab");
  await expect(toggle).toBeFocused();
  await page.keyboard.press("Space");
  await expect(toggle).not.toBeChecked();
  await button.click();
  await expect(controls).toContainText("Checking…");
  await expect(button).toBeDisabled();
  state = { ...state, status: "waiting", availableVersion: "1.2.4" };
  await expect(controls).toContainText("Version 1.2.4 available. Turn on automatic updates to install it.");
  await expect(controls).toContainText("Update available");
  await expect(toggle).not.toBeChecked();
  await toggle.click();
  await expect(controls).toContainText("Checking…");
  state = { ...state, status: "waiting", availableVersion: "1.2.4", detail: "ExUI will restart after ten idle seconds." };
  await expect(controls).toContainText("Waiting to install");
  await expect(controls).toContainText("ExUI will restart after ten idle seconds.");
  expect(actions).toEqual([{ action: "configure", enabled: false }, { action: "check" }, { action: "configure", enabled: true }]);

  state = { ...state, status: "installing" };
  await expect(button).toBeDisabled();
  await expect(toggle).toBeDisabled();
  state = { ...state, status: "rolledBack", detail: "The new version could not start. ExUI restored the previous release." };
  await expect(controls).toContainText("Previous version restored");
  await expect(controls).toContainText("Version 1.2.3");
  await expect(controls).not.toContainText("1.2.4 available");
  await expect(button).toBeEnabled();
  check();
});

test("a rejected switch change keeps the saved state and the external label working", async ({ page }) => {
  const changes: boolean[] = [];
  let reads = 0;
  await page.route("**/api/control/updates", (route) => {
    if (route.request().method() === "POST") {
      changes.push(route.request().postDataJSON().enabled);
      return route.fulfill({ status: 409, json: { error: { message: "Update already in progress" } } });
    }
    reads++;
    return route.fulfill({ json: initial });
  });
  await page.goto("/control?section=advanced");
  const toggle = panel(page).getByRole("switch", { name: "Automatic ExUI updates" });
  await toggle.scrollIntoViewIfNeeded();
  await expect(toggle.locator("canvas[data-painted]")).toBeVisible();
  await expect(toggle).toBeChecked();
  for (const activate of [
    () => toggle.click(),
    () => toggle.press("Space"),
    () => panel(page).getByText("Automatic updates", { exact: true }).click(),
  ]) {
    const requests = changes.length;
    const before = reads;
    await activate();
    await expect.poll(() => changes.length).toBe(requests + 1);
    await expect.poll(() => reads).toBeGreaterThan(before);
    await expect(toggle).toBeEnabled();
    await expect(toggle).toBeChecked();
    await expect(toggle.locator("canvas[data-painted]")).toBeVisible();
  }
  expect(changes).toEqual([false, false, false]);
});

test("a poll that locks a switch cancels the gesture even if the lock clears before release", async ({ page }) => {
  const changes: boolean[] = [];
  let status = "waiting";
  await page.route("**/api/control/updates", (route) => {
    if (route.request().method() === "POST") changes.push(route.request().postDataJSON().enabled);
    return route.fulfill({ json: { ...initial, status, availableVersion: "1.2.4" } });
  });
  await page.goto("/control?section=advanced");
  const toggle = panel(page).getByRole("switch", { name: "Automatic ExUI updates" });
  await toggle.scrollIntoViewIfNeeded();
  await expect(toggle).toBeEnabled();
  const box = (await toggle.boundingBox())!;
  await page.mouse.move(box.x + 60, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.move(box.x + 28, box.y + box.height / 2, { steps: 6 });
  status = "checking";
  await expect(toggle).toBeDisabled();
  status = "waiting";
  await expect(toggle).toBeEnabled();
  const nextPoll = page.waitForResponse((response) =>
    response.url().endsWith("/api/control/updates") && response.request().method() === "GET");
  await page.mouse.up();
  await nextPoll;
  expect(changes).toHaveLength(0);
  await toggle.press("Space");
  await expect.poll(() => changes.length).toBe(1);
  await expect(toggle).toBeEnabled();
  expect(changes).toEqual([false]);
});

test("signed update errors stay legible in narrow, dark and enlarged layouts", async ({ page }) => {
  const check = watchConsole(page);
  await page.emulateMedia({ colorScheme: "dark", reducedMotion: "reduce" });
  await page.route("**/api/control/updates", (route) => route.fulfill({ json: {
    ...initial, channel: "https", status: "failed", detail: "ExUI couldn’t verify the signature for this release. Your current version is still running.",
  } }));
  await page.goto("/control?section=advanced");
  await expect(panel(page)).toContainText("Update failed");
  await expect(panel(page)).toContainText("Online releases via HTTPS");
  for (const width of [768, 375, 320]) {
    await page.setViewportSize({ width, height: 812 });
    await checkLayout(page, String(width));
  }
  await page.setViewportSize({ width: 1280, height: 820 });
  await page.evaluate(() => { document.documentElement.style.zoom = "200%"; });
  await checkLayout(page, "zoom");
  check();
});

test("the installed update service saves the switch and handles an explicit check", async ({ page }) => {
  const check = watchConsole(page);
  const health = await (await page.request.get("/api/health")).json();
  await page.goto("/control?section=advanced");
  const controls = panel(page);
  const toggle = controls.getByRole("switch", { name: "Automatic ExUI updates" });
  await expect(controls).toContainText("Version " + health.version);
  await expect(toggle).toBeChecked();
  await toggle.click();
  await expect(controls).toContainText("Automatic updates off");
  await page.reload();
  await expect(toggle).not.toBeChecked();
  await controls.getByRole("button", { name: "Check for updates" }).click();
  await expect(controls).toContainText("Last checked");
  await expect(toggle).not.toBeChecked();
  await toggle.click();
  await expect(toggle).toBeChecked();
  await expect(toggle).toBeEnabled();
  await expect(controls).toContainText(/Up to date|No local release has been published yet/);
  await checkLayout(page, "installed");
  check();
});
