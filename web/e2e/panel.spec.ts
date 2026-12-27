import { expect, type Page } from "@playwright/test";
import { openHome, signedInTest as test, startSession, watchConsole } from "./helpers";

// The session panel beside the chat (open by default on landscape screens).

const panel = (page: Page) => page.getByRole("complementary", { name: "Session panel" });
const tab = (page: Page, name: string) => panel(page).getByRole("tab", { name: new RegExp(`^${name}`) });

test.describe("session panel", () => {
  test("changes list what Codex wrote; rewind previews, then puts the file back", async ({ page }) => {
    const check = watchConsole(page);
    await openHome(page);
    await startSession(page, "please write a file");
    await page.getByRole("button", { name: /^Allow/ }).first().click();
    await expect(page.getByText("I created")).toBeVisible();

    await expect(tab(page, "Changes")).toHaveAttribute("aria-selected", "true");
    const file = panel(page).getByRole("button", { name: /fake-output\.txt/ });
    await expect(file).toContainText("+1");
    // "Show in conversation" focuses the call in the transcript.
    await file.click();
    await panel(page).getByRole("button", { name: "Show in conversation" }).click();
    await expect(page.locator("[data-tool-id] > button").filter({ hasText: "fake-output.txt" })).toBeFocused();

    await panel(page).getByRole("button", { name: "Rewind…" }).click();
    const dialog = page.getByRole("dialog", { name: "Rewind files" });
    await dialog.getByRole("radio", { name: /please write a file/ }).check();
    await expect(dialog.getByText(/Takes out 1 and puts back 0 lines in 1 file/)).toBeVisible();
    await expect(dialog.getByText("fake-output.txt")).toBeVisible();
    await dialog.getByRole("button", { name: "Rewind files" }).click();
    await expect(page.getByRole("status").getByText("Files rewound")).toBeVisible();
    check();
  });

  test("todos show only when the session has a list", async ({ page }) => {
    const check = watchConsole(page);
    await openHome(page);
    await startSession(page, "please track some todos");
    await expect(page.getByText("Two of three done")).toBeVisible();
    await expect(tab(page, "Todos")).toContainText("2/3");
    await tab(page, "Todos").click();
    await expect(panel(page).getByText("2 of 3")).toBeVisible();
    // The item in progress reads in its active form, as in Codex.
    await expect(panel(page).getByText("Running the tests")).toBeVisible();
    check();
  });

  test("subagents show their progress", async ({ page }) => {
    const check = watchConsole(page);
    await openHome(page);
    await startSession(page, "delegate a task");
    await expect(page.getByText("The subagent counted 12 lines")).toBeVisible();
    await expect(tab(page, "Todos")).toHaveCount(0);
    await tab(page, "Tasks").click();
    const row = panel(page).getByRole("button", { name: /Count lines/ });
    await expect(row).toContainText("4 steps");
    await row.click();
    await expect(panel(page).getByText("README.md has 12 lines.")).toBeVisible();
    await page.reload();
    await tab(page, "Tasks").click();
    await expect(row).toContainText("4 steps");
    check();
  });

  test("the plan waits for you, then shows as approved", async ({ page }) => {
    const check = watchConsole(page);
    await openHome(page);
    await startSession(page, "make a plan");
    await tab(page, "Plan").click();
    await expect(panel(page).getByText("Waiting for you")).toBeVisible();
    await expect(panel(page).getByRole("heading", { name: "Plan: add a README" })).toBeVisible();
    await page.getByRole("button", { name: "Approve without prompts" }).click();
    await expect(page.getByText("Plan approved. Starting now.")).toBeVisible();
    await expect(panel(page).getByText("Approved", { exact: true })).toBeVisible();
    check();
  });

  test("context usage, and the chosen tab survives a reload", async ({ page }) => {
    const check = watchConsole(page);
    await openHome(page);
    await startSession(page, "hello from the panel");
    await expect(page.getByText("You said:")).toBeVisible();
    await tab(page, "Context").click();
    await expect(panel(page).getByText(/\d+% used/)).toBeVisible();
    await expect(panel(page).getByText("Messages")).toBeVisible();
    await page.reload();
    await expect(tab(page, "Context")).toHaveAttribute("aria-selected", "true");
    // Closing the panel is remembered too.
    await panel(page).getByRole("button", { name: "Close session panel" }).click();
    await expect(panel(page)).toHaveCount(0);
    await page.reload();
    await expect(page.getByRole("button", { name: "Show session panel" })).toBeVisible();
    await page.getByRole("button", { name: "Show session panel" }).click();
    await expect(panel(page)).toBeVisible();
    check();
  });
});
