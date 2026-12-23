import { readFileSync } from "node:fs";
import { expect, type Page } from "@playwright/test";
import { openHome, signedInTest as test, startSession, watchConsole } from "./helpers";

// Finding and reusing past work: search inside conversations, branching from a message,
// exporting, archiving.

const idle = (page: Page) => expect(page.getByRole("button", { name: "Stop Codex" })).toHaveCount(0, { timeout: 15_000 });

test.describe("search and reuse", () => {
  test("search finds words Codex said, with the passage", async ({ page }) => {
    const check = watchConsole(page);
    await openHome(page);
    await startSession(page, "keep a todo list for the search test");
    await expect(page.getByText("Two of three done")).toBeVisible();
    await idle(page);
    // The index picks the transcript up within a couple of seconds.
    await expect(async () => {
      await page.keyboard.press("ControlOrMeta+k");
      await page.getByPlaceholder(/Search sessions/).fill("running the tes");
      await expect(page.getByRole("option").filter({ hasText: "keep a todo list" }).locator("mark").first()).toBeVisible({ timeout: 1500 });
    }).toPass({ timeout: 20_000 });
    await expect(page.getByRole("option").filter({ hasText: "keep a todo list" })).toContainText("running the tests");
    await page.keyboard.press("Escape");
    check();
  });

  test("editing a message starts a new branch and keeps the original", async ({ page }) => {
    const check = watchConsole(page);
    await openHome(page);
    await startSession(page, "first message for branching");
    await expect(page.getByText("You said:").first()).toBeVisible();
    await idle(page);
    const box = page.getByRole("textbox", { name: "Message Codex" });
    await box.fill("second message for branching");
    await box.press("Enter");
    await idle(page);
    const original = page.url();

    const second = page.locator("[data-item-key]").filter({ hasText: "second message for branching" }).first();
    await second.hover();
    await second.getByRole("button", { name: "Edit and send as a new branch" }).click();
    const editor = page.getByRole("textbox", { name: "Edited message" });
    await editor.fill("a changed second message");
    await page.getByRole("button", { name: "Send as new branch" }).click();
    await expect(page).not.toHaveURL(original);
    await expect(page.getByText("a changed second message").first()).toBeVisible();

    // The original conversation is untouched (the branch shows up in the sidebar as its own session).
    await page.goto(original);
    const conversation = page.locator('section[aria-label="Conversation"]');
    await expect(conversation.getByText("second message for branching").first()).toBeVisible();
    await expect(conversation.getByText("a changed second message")).toHaveCount(0);
    await expect(page.getByRole("navigation", { name: "Sessions" }).getByText("a changed second message")).toBeVisible();
    check();
  });

  test("export downloads the conversation as Markdown", async ({ page }) => {
    const check = watchConsole(page);
    await openHome(page);
    await startSession(page, "hello for the export");
    await expect(page.getByText("You said:").first()).toBeVisible();
    await idle(page);
    await page.getByRole("button", { name: "Session actions" }).click();
    const download = page.waitForEvent("download");
    await page.getByRole("menuitem", { name: "Export as Markdown" }).click();
    const file = await download;
    expect(file.suggestedFilename()).toMatch(/\.md$/);
    const text = readFileSync((await file.path())!, "utf8");
    expect(text).toContain("## You");
    expect(text).toContain("hello for the export");
    expect(text).toContain("## Codex");
    check();
  });

  test("archived sessions can be found and brought back", async ({ page }) => {
    const check = watchConsole(page);
    await openHome(page);
    await startSession(page, "a session to archive");
    await expect(page.getByText("You said:").first()).toBeVisible();
    await idle(page);
    await page.getByRole("button", { name: "Session actions" }).click();
    await page.getByRole("menuitem", { name: "Archive" }).click();
    await expect(page).toHaveURL(/\/$/);
    const sidebar = page.getByRole("navigation", { name: "Sessions" });
    await expect(sidebar.getByText("a session to archive")).toHaveCount(0);

    await sidebar.getByRole("button", { name: "Archived sessions" }).click();
    const dialog = page.getByRole("dialog", { name: "Archived sessions" });
    await expect(dialog.getByText("a session to archive")).toBeVisible();
    await dialog.getByRole("button", { name: "Unarchive a session to archive" }).click();
    await expect(page.getByText("Back in the sidebar")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(sidebar.getByText("a session to archive")).toBeVisible();
    check();
  });
});

test.describe("trust that scales", () => {
  test("an edit in the project points to rewind availability and changes offer review, commit and PR", async ({ page }) => {
    const check = watchConsole(page);
    await openHome(page);
    await startSession(page, "please write a file");
    const card = page.getByRole("region", { name: "Codex is waiting for you" });
    await expect(card.getByText("Check Changes for available rewind points.")).toBeVisible();
    await card.getByRole("button", { name: /^Allow/ }).first().click();
    await expect(page.getByText("I created")).toBeVisible();
    await idle(page);

    const panel = page.getByRole("complementary", { name: "Session panel" });
    await panel.getByRole("tab", { name: /^Changes/ }).click();
    await expect(panel.getByText("Ask Codex to")).toBeVisible();
    await panel.getByRole("button", { name: "Review" }).click();
    await expect(page.getByText("Asked Codex")).toBeVisible();
    await expect(page.locator('section[aria-label="Conversation"]').getByText(/Review the changes you made in this session/).first()).toBeVisible();
    check();
  });
});
