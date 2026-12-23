import { expect } from "@playwright/test";
import { openHome, signedInTest as test, startSession, watchConsole } from "./helpers";

// What waits for you shows wherever you are: the "Needs you" chip, the W key and the palette.

test.describe("waiting for you", () => {
  test("a session waiting for an answer shows from elsewhere and takes you there", async ({ page }) => {
    const check = watchConsole(page);
    await openHome(page);
    await startSession(page, "please edit a file");
    await expect(page.getByRole("button", { name: /^Allow/ }).first()).toBeVisible();
    const sessionUrl = page.url();

    // On its own page the card is in front of you: no chip for it.
    await expect(page.getByRole("button", { name: /^Waiting for you/ })).toHaveCount(0);

    await page.goto("/");
    const chip = page.getByRole("button", { name: /^Waiting for you/ });
    await expect(chip).toBeVisible();
    await chip.click();
    await expect(page).toHaveURL(sessionUrl);

    // W from anywhere (not while typing) goes to it too.
    await page.goto("/control");
    await page.locator("body").click({ position: { x: 2, y: 2 } });
    await page.keyboard.press("w");
    await expect(page).toHaveURL(sessionUrl);

    // The palette lists it first (once the app has loaded: keys pressed before that go nowhere).
    await openHome(page);
    await page.keyboard.press("ControlOrMeta+k");
    await expect(page.getByRole("group", { name: "Waiting for you" }).getByRole("option")).toHaveCount(1);
    await page.keyboard.press("Escape");

    // Answered: nothing waits any more.
    await page.goto(sessionUrl);
    await page.getByRole("button", { name: /^Allow/ }).first().click();
    await page.goto("/");
    await expect(page.getByRole("button", { name: /^Waiting for you/ })).toHaveCount(0);
    check();
  });
});

test.describe("board", () => {
  test("shows each session by what it needs, and opens it", async ({ page }) => {
    const check = watchConsole(page);
    await openHome(page);
    await startSession(page, "please edit something on the board");
    await expect(page.getByRole("button", { name: /^Allow/ }).first()).toBeVisible();
    const sessionUrl = page.url();
    await page.getByRole("navigation", { name: "Sessions" }).getByRole("button", { name: /^Board/ }).click();
    await expect(page).toHaveURL(/\/board$/);
    const needs = page.getByRole("region", { name: /Needs you/ });
    await needs.getByRole("link", { name: /please edit something on the board/ }).click();
    await expect(page).toHaveURL(sessionUrl);
    check();
  });
});
