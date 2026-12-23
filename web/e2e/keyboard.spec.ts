import { expect, type Page } from "@playwright/test";
import { openHome, signedInTest as test, startSession, watchConsole } from "./helpers";

// The keyboard layer (lib/shortcuts.ts). Single-letter keys only fire when nothing is being typed,
// so each test first moves focus off the message box.

const blur = (page: Page) => page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
const composer = (page: Page) => page.getByRole("textbox", { name: "Message Codex" });
// After blur the body contains both messages. Wait for a specific row to take focus.
const focusedMessage = (page: Page) => page.locator('[aria-label="Conversation"] [data-item-key]:focus');

test.describe("keyboard", () => {
  test("? shows the shortcuts; c goes back to the message box without typing a c", async ({ page }) => {
    const check = watchConsole(page);
    await openHome(page);
    await blur(page);
    await page.keyboard.press("?");
    const sheet = page.getByRole("dialog", { name: "Keyboard shortcuts" });
    await expect(sheet).toBeVisible();
    await expect(sheet.getByText("Next message")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(sheet).toBeHidden();
    await blur(page);
    await page.keyboard.press("c");
    await expect(composer(page)).toBeFocused();
    await expect(composer(page)).toHaveValue("");
    // While typing, single letters are just letters.
    await page.keyboard.press("j");
    await expect(composer(page)).toHaveValue("j");
    check();
  });

  test("j / k move between messages, ] to the next tool call", async ({ page }) => {
    const check = watchConsole(page);
    await openHome(page);
    await startSession(page, "please write a file");
    await page.getByRole("button", { name: /^Allow/ }).first().click();
    await expect(page.getByText("I created")).toBeVisible();
    await expect(page.getByRole("button", { name: "Stop Codex" })).toHaveCount(0);
    await blur(page);
    await page.keyboard.press("k");
    await expect(focusedMessage(page)).toContainText("I created");
    await page.keyboard.press("k");
    await expect(focusedMessage(page)).toContainText("please write a file");
    await page.keyboard.press("j");
    await expect(focusedMessage(page)).toContainText("I created");
    // A message's own tool calls come after it: ] goes into them, [ back to earlier ones.
    await page.keyboard.press("]");
    await expect(page.locator("[data-tool-id] > button").filter({ hasText: "fake-output.txt" })).toBeFocused();
    await page.keyboard.press("[");
    await expect(page.locator("[data-tool-id] > button").filter({ hasText: "fake-output.txt" })).toBeFocused();
    check();
  });

  test("⌃. moves into the session panel and back; ⌃` into the terminal and back", async ({ page }) => {
    const check = watchConsole(page);
    await openHome(page);
    await startSession(page, "hello from the keyboard");
    await expect(page.getByText("You said:")).toBeVisible();
    const panel = page.getByRole("complementary", { name: "Session panel" });

    await page.keyboard.press("Control+Period");
    await expect(panel.getByRole("tab", { name: /^Changes/ })).toBeFocused();
    await page.keyboard.press("Control+Period");
    await expect(panel.getByRole("tablist")).toHaveCount(0);
    await expect(composer(page)).toBeFocused();
    await page.keyboard.press("Control+Period");
    await expect(panel.getByRole("tab", { name: /^Changes/ })).toBeFocused();

    await page.keyboard.press("Control+Backquote");
    await expect(panel.locator(".xterm-rows")).toContainText("fake codex (interactive)");
    await expect(page.locator(".xterm-helper-textarea")).toBeFocused();
    // From inside the terminal the same keys reach the app, not the program.
    await page.keyboard.press("Control+Backquote");
    await expect(page.locator(".xterm-helper-textarea")).not.toBeFocused();
    await page.keyboard.press("Control+Backquote");
    await expect(page.locator(".xterm-helper-textarea")).toBeFocused();
    await page.getByRole("button", { name: "Close terminal" }).click();
    check();
  });

  test("⌃1 opens the first session in the sidebar", async ({ page }) => {
    const check = watchConsole(page);
    await openHome(page);
    await startSession(page, "hello from session one");
    await expect(page.getByText("You said:")).toBeVisible();
    await page.goto("/");
    await expect(page.getByRole("heading", { name: "What should we work on?" })).toBeVisible();
    await page.keyboard.press("Control+Digit1");
    await expect(page).toHaveURL(/\/s\?id=/);
    check();
  });
});
