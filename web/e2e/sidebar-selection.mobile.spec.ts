import { expect } from "@playwright/test";
import { openHome, signedInTest as test, watchConsole } from "./helpers";

test("phone drawer deletes only the selected session without opening it", async ({ page }) => {
  const check = watchConsole(page);
  await page.emulateMedia({ colorScheme: "dark" });
  await page.setViewportSize({ width: 320, height: 680 });
  const defaults = { cwd: "/demo/Design", live: null, external: false, pinned: false, archived: false, updatedAt: new Date().toISOString() };
  let rows = [
    { ...defaults, sessionId: "early", title: "Early layout with a title longer than the narrow drawer" },
    { ...defaults, sessionId: "final", title: "Final layout" },
  ];
  const deleted: string[] = [];
  await page.route("**/api/sessions**", (route, request) => {
    const path = new URL(request.url()).pathname;
    if (request.method() === "GET" && path === "/api/sessions") return route.fulfill({ json: rows });
    if (request.method() !== "DELETE") return route.fulfill({ status: 405 });
    deleted.push(path);
    rows = rows.filter((row) => path !== "/api/sessions/" + row.sessionId);
    return route.fulfill({ status: 204 });
  });
  await openHome(page);
  const home = page.url();
  await page.getByRole("button", { name: "Open sessions" }).tap();
  const drawer = page.getByRole("dialog", { name: "Sessions", exact: true });
  const select = drawer.getByRole("button", { name: /^Select( sessions)?$/i });
  await select.tap();
  const row = drawer.getByRole("checkbox", { name: /Early layout/ });
  await row.tap();
  await expect(row).toBeChecked();
  await expect(page).toHaveURL(home);
  await expect(drawer.getByRole("button", { name: /^Delete/ })).toBeInViewport({ ratio: 1 });
  expect(await drawer.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
  if (process.env.EXUI_SHOTS_DIR) await page.screenshot({ path: process.env.EXUI_SHOTS_DIR + "/sidebar-mobile.png", scale: "css", animations: "disabled" });
  await drawer.getByRole("button", { name: /^Delete/ }).tap();
  const dialog = page.getByRole("dialog", { name: /^Delete/ });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole("button", { name: "Move to Trash" })).toBeInViewport({ ratio: 1 });
  expect(await dialog.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
  // The dialog can open before its canvas gets sized. Check the painted frame too.
  await expect(dialog.locator(".popup-plane")).toHaveAttribute("data-glass-ready", "");
  expect(await dialog.evaluate(el => [el, ...el.children].every(node => node.scrollWidth <= node.clientWidth))).toBe(true);
  if (process.env.EXUI_SHOTS_DIR) await page.screenshot({ path: process.env.EXUI_SHOTS_DIR + "/sidebar-mobile-confirm.png", scale: "css", animations: "disabled" });
  await dialog.getByRole("button", { name: "Move to Trash" }).tap();
  await expect(select).toBeVisible();
  await expect(drawer).not.toContainText("Early layout");
  await expect(drawer.getByRole("button", { name: /Final layout/ })).toBeVisible();
  expect(deleted).toEqual(["/api/sessions/early"]);
  await expect(page).toHaveURL(home);
  check();
});
