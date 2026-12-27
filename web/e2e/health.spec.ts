import { expect, type Page } from "@playwright/test";
import { signedInTest as test } from "./helpers";

const unavailable = { status: 503, json: { error: { code: "busy", message: "Try again later." } } };

async function signInTerminal(page: Page, provider: "Antigravity" | "Codex") {
  const sent: string[] = [];
  let closes = 0;
  await page.route("**/api/system/doctor", (r) => r.fulfill({ json: {
    cli: { found: provider === "Codex" },
    checks: [{ id: "auth", ok: false, title: "Signed out of " + provider, detail: "Test sign-in", fix: provider === "Codex" ? "login" : "agy-login" }],
  } }));
  await page.route("**/api/control/account", (r) => r.fulfill({ json: { loggedIn: false } }));
  await page.route("**/api/terminals", (route) => {
    if (route.request().method() !== "POST") return route.continue();
    sent.push(route.request().postDataJSON().kind);
    // The Rust test runs the provider fixture. Use an idle sandbox shell for
    // browser close/retry so the process can't exit before the forced failure.
    return route.continue({ postData: JSON.stringify({ kind: "shell" }) });
  });
  await page.route("**/api/terminals/*", (route) => {
    if (route.request().method() !== "DELETE" || ++closes !== 1) return route.continue();
    return route.fulfill(unavailable);
  });
  if (provider === "Antigravity") {
    await page.goto("/");
    await expect(page.getByText("Sign in to Codex", { exact: true })).toHaveCount(0);
    await page.getByRole("link", { name: "Sign in to Antigravity" }).click();
    await page.getByRole("button", { name: "Sign in to Antigravity" }).click();
  } else {
    await page.goto("/control?section=account");
    await page.getByRole("button", { name: "Sign in…", exact: true }).click();
  }
  const dialog = page.getByRole("dialog", { name: "Sign in to " + provider });
  await expect(dialog.locator(".xterm")).toBeVisible();
  expect(sent).toEqual([provider === "Codex" ? "login" : "agy_login"]);
  const close = dialog.getByRole("button", { name: "Close", exact: true });
  await close.click();
  await expect(dialog.getByRole("alert")).toContainText("Try again later");
  await expect(dialog.locator(".xterm")).toBeVisible();
  await close.click();
  await expect(dialog).toBeHidden();
  expect(closes).toBe(2);
}

test("Antigravity-only Home opens the correct sign-in and retries failed Close", async ({ page }) => {
  await signInTerminal(page, "Antigravity");
});

test("Account keeps the sign-in terminal visible until Close succeeds", async ({ page }) => {
  await signInTerminal(page, "Codex");
});

test("Home refreshes sign-in status immediately after logout", async ({ page }) => {
  let loggedIn = true;
  let checks = 0;
  await page.route("**/api/system/doctor", (r) => {
    checks++;
    return r.fulfill({ json: { cli: { found: true }, checks: loggedIn ? [] : [{ id: "auth", ok: false, title: "Sign in to Codex first", detail: "Required", fix: "login" }] } });
  });
  await page.route("**/api/control/account", (r) => r.fulfill({ json: { loggedIn, authMethod: "chatgpt" } }));
  await page.route("**/api/control/account/logout", (r) => {
    loggedIn = false;
    return r.fulfill({ status: 204 });
  });
  await page.goto("/");
  await expect.poll(() => checks).toBeGreaterThan(0);
  await page.getByText("Control Center", { exact: true }).first().click();
  await page.getByRole("link", { name: /Account/ }).first().click();
  const prior = checks;
  await page.getByRole("button", { name: "Sign out", exact: true }).click();
  await page.getByRole("button", { name: "Sign out", exact: true }).last().click();
  await expect.poll(() => loggedIn).toBe(false);
  await expect(page.getByText("Signed out", { exact: true }).first()).toBeVisible();
  await page.goBack();
  await page.goBack();
  await expect(page.getByText("Sign in to Codex first")).toBeVisible();
  expect(checks).toBeGreaterThan(prior);
});

test("Overview and Board distinguish failed reads from healthy or empty results", async ({ page }) => {
  let failed = true;
  await page.route("**/api/system/doctor", (r) => r.fulfill(failed ? unavailable : { json: { cli: { found: true }, checks: [] } }));
  await page.route("**/api/control/account", (r) => r.fulfill(failed ? unavailable : { json: { loggedIn: true } }));
  let limitsFailed = false;
  await page.route("**/api/control/usage", (r) => r.fulfill({ json: { refreshFailed: limitsFailed, observedAt: Date.now() } }));
  await page.goto("/control?section=overview");
  const warning = page.getByRole("alert").filter({ hasText: "Some checks couldn’t run" });
  await expect(warning).toBeVisible();
  await expect(page.getByText("Account status unavailable")).toBeVisible();
  await expect(page.getByText("Everything looks good.")).toHaveCount(0);
  await expect(page.getByText("Signed out", { exact: true })).toHaveCount(0);
  failed = false;
  await warning.getByRole("button", { name: "Retry" }).click();
  await expect(page.getByText("Everything looks good.")).toBeVisible();
  limitsFailed = true;
  await page.reload();
  await expect(warning).toContainText("Couldn’t refresh plan limits.");
  await expect(page.getByText("Everything looks good.")).toHaveCount(0);
  limitsFailed = false;
  await warning.getByRole("button", { name: "Retry" }).click();
  await expect(page.getByText("Everything looks good.")).toBeVisible();
  failed = true;
  await page.route("**/api/sessions?*", (r) => r.fulfill(failed ? unavailable : { json: [] }));
  await page.goto("/board");
  const board = page.getByRole("alert").filter({ hasText: "Couldn’t load sessions" });
  await expect(board).toBeVisible();
  await expect(page.locator('section[aria-labelledby^="col-"]')).toHaveCount(0);
  failed = false;
  await board.getByRole("button", { name: "Retry" }).click();
  await expect(page.locator('section[aria-labelledby^="col-"]')).toHaveCount(4);
});
