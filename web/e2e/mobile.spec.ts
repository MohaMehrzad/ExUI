import { expect } from "@playwright/test";
import { openHome, signedInTest as test, startSession, watchConsole } from "./helpers";

const shots = () => process.env.EXUI_E2E_DIR!;

test("phone layout: drawer, composer and permission card", async ({ page }) => {
  const check = watchConsole(page);
  await openHome(page);
  await page.screenshot({ path: `${shots()}/mobile-home.png` });
  await page.getByRole("button", { name: "Open sessions" }).click();
  await expect(page.getByRole("dialog", { name: "Sessions" })).toBeVisible();
  await page.screenshot({ path: `${shots()}/mobile-drawer.png` });
  await page.mouse.click(380, 400);
  await startSession(page, "please write a file");
  await expect(page.getByRole("button", { name: /^Allow/ }).first()).toBeVisible();
  await expect(page.getByRole("main").getByText("please write a file").first()).toBeVisible();
  // Touch targets on the card are comfortably large.
  const box = await page.getByRole("button", { name: /^Allow/ }).first().boundingBox();
  expect(box!.height).toBeGreaterThanOrEqual(36);
  await page.screenshot({ path: `${shots()}/mobile-permission.png` });
  // No horizontal scrolling at phone width.
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  expect(overflow).toBeLessThanOrEqual(0);
  check();
});

test("phone layout: Control Center list, a section and back", async ({ page }) => {
  const check = watchConsole(page);
  await openHome(page);
  await page.goto("/control");
  await expect(page.getByRole("heading", { name: "Control Center" })).toBeVisible();
  await page.getByRole("link", { name: /Permissions/ }).click();
  await expect(page.getByRole("heading", { name: "Permissions" })).toBeVisible();
  await page.screenshot({ path: `${shots()}/mobile-control-permissions.png`, fullPage: true });
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  expect(overflow).toBeLessThanOrEqual(0);
  await page.getByRole("link", { name: "Control Center" }).first().click();
  await expect(page.getByRole("link", { name: /MCP servers/ })).toBeVisible();
  check();
});
