import { expect, type Locator } from "@playwright/test";
import { join } from "node:path";
import { openHome, root, signedInTest as test, startSession, watchConsole } from "./helpers";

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

async function reachable(target: Locator) {
  await expect(target).toBeVisible();
  await expect.poll(() => target.evaluate((el) => {
    const r = el.getBoundingClientRect();
    const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
    return r.top >= -1 && r.left >= -1 && r.bottom <= innerHeight + 1 && r.right <= innerWidth + 1 && el.contains(hit);
  }), { message: `Expected ${target} to be on screen and reachable` }).toBe(true);
}

test("a permission request leaves the draft and decision controls usable across rotation", async ({ page }) => {
  const check = watchConsole(page);
  await startSession(page, "Write a welcome note for the project.");
  const allow = page.getByRole("button", { name: /^Allow once/ });
  const box = page.getByRole("textbox", { name: "Message Codex" });
  await expect(allow).toBeVisible();
  await box.fill("Follow up after review");
  await box.blur();
  for (const [width, height] of [[320, 568], [640, 320], [568, 320], [390, 844]] as const) {
    await page.setViewportSize({ width, height });
    await reachable(allow);
    await reachable(page.getByRole("button", { name: /^Deny/ }));
    await reachable(page.getByRole("button", { name: "More permission options" }));
    await reachable(box);
    await reachable(page.getByRole("button", { name: "Queue message" }));
  }
  await allow.tap();
  await expect(page.getByText("I created")).toBeVisible();
  await expect(box).toHaveValue("Follow up after review");
  check();
});

test("long text, ten photos and a narrow dock do not cover the send or removal controls", async ({ page }) => {
  const check = watchConsole(page);
  await startSession(page, "First reply before adding images");
  await expect(page.getByRole("button", { name: "Copy code" })).toBeVisible();
  const box = page.getByRole("textbox", { name: "Message Codex" });
  const attach = Array<string>(10).fill(join(root, "web/public/icon-192.png"));
  await page.locator('input[type="file"]').first().setInputFiles(attach);
  await expect(page.getByAltText("Attachment 10")).toBeAttached();
  const message = "Keep my draft while I rotate the screen. ".repeat(60);
  await box.fill(message);
  await page.setViewportSize({ width: 320, height: 480 });
  const options = page.getByRole("button", { name: "Chat options" });
  await options.tap();
  const send = page.getByRole("button", { name: "Send message" });
  const remove = page.getByRole("button", { name: "Remove attachment 1", exact: true });
  await reachable(send);
  await reachable(remove);
  await page.setViewportSize({ width: 568, height: 320 });
  await page.getByRole("button", { name: "Show session panel" }).tap();
  await expect(page.getByRole("tablist", { name: "Session details" })).toBeVisible();
  await reachable(page.getByRole("tab", { name: "Tasks" }));
  await reachable(page.getByRole("button", { name: /^Model:/ }));
  await reachable(page.getByRole("button", { name: /^Permission mode/ }));
  await reachable(remove);
  await reachable(send);
  await remove.tap();
  await expect(page.getByRole("group", { name: "Attachments" }).getByRole("img")).toHaveCount(9);
  await expect(box).toHaveValue(message);
  await expect(send).toBeEnabled();
  check();
});

test("a keyboard leaves the message and send controls reachable, while pinch zoom keeps the layout", async ({ page }) => {
  const check = watchConsole(page);
  const box = page.getByRole("textbox", { name: "Message Codex" });
  const send = page.getByRole("button", { name: /^(?:(?:Send|Queue) message|Choose folder before sending)$/ });
  await page.setViewportSize({ width: 375, height: 667 });

  // Chromium's mobile emulation has no system keyboard. Move the visual
  // viewport independently of the layout viewport, as on a physical phone.
  async function viewport(height: number, offsetTop: number, scale = 1) {
    await page.evaluate((props) => {
      const vv = window.visualViewport!;
      for (const [key, value] of Object.entries(props)) {
        Object.defineProperty(vv, key, { value, configurable: true });
      }
      vv.dispatchEvent(new Event("resize"));
      vv.dispatchEvent(new Event("scroll"));
    }, { height, offsetTop, scale });
  }

  async function aboveKeyboard() {
    await viewport(357, 34);
    for (const target of [box, send]) {
      await expect.poll(() => target.evaluate((el) => {
        const r = el.getBoundingClientRect();
        const vv = window.visualViewport!;
        return r.top >= vv.offsetTop && r.bottom <= vv.offsetTop + vv.height;
      })).toBe(true);
      await reachable(target);
    }
  }

  await openHome(page);
  await box.fill("A draft before choosing a folder");
  await aboveKeyboard();
  await viewport(357, 34, 1.8);
  await expect.poll(() => page.getByRole("main").evaluate((el) => el.getBoundingClientRect().bottom)).toBe(667);
  await viewport(667, 0);
  await expect(box).toHaveValue("A draft before choosing a folder");

  await startSession(page, "Write a welcome note for the project.");
  const allow = page.getByRole("button", { name: /^Allow once/ });
  await expect(allow).toBeVisible();
  await box.fill("Keep this follow-up");
  await aboveKeyboard();
  await viewport(667, 0);
  await allow.tap();
  await expect(page.getByText("I created")).toBeVisible();
  await box.focus();
  await aboveKeyboard();
  await viewport(667, 0);
  await expect(box).toHaveValue("Keep this follow-up");
  await reachable(send);
  check();
});
