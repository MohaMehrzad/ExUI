import { expect } from "@playwright/test";
import { openHome, signedInTest as test, startSession, watchConsole } from "./helpers";

test.describe("sessions", () => {
  test("new session streams, then survives a reload", async ({ page }) => {
    const check = watchConsole(page);
    await openHome(page);
    await startSession(page, "hello from e2e");
    await expect(page.getByText("You said:")).toBeVisible();
    await expect(page.getByText("hello from e2e").first()).toBeVisible();
    await expect(page.getByRole("button", { name: "Copy code" })).toBeVisible();
    // Reload: the transcript comes back from disk with no duplicates.
    await page.reload();
    await expect(page.getByText("You said:")).toHaveCount(1);
    check();
  });

  test("permission card: allow and deny", async ({ page }) => {
    const check = watchConsole(page);
    await openHome(page);
    await startSession(page, "please write a file");
    await expect(page.getByRole("heading", { name: /Create .*fake-output\.txt\?/ })).toBeVisible();
    await expect(page).toHaveTitle(/^\(1\)/);
    await page.getByRole("button", { name: /^Allow/ }).first().click();
    await expect(page.getByText("I created")).toBeVisible();
    await expect(page).not.toHaveTitle(/^\(1\)/);

    const box = page.getByRole("textbox", { name: "Message Codex" });
    await box.fill("write another file");
    await box.press("Enter");
    await page.getByRole("button", { name: /^Deny/ }).click();
    await page.getByPlaceholder("Tell Codex what to do instead (optional)").fill("not now");
    await page.getByRole("button", { name: "Deny", exact: true }).click();
    await expect(page.getByText("ok, skipped")).toBeVisible();
    check();
  });

  test("Enter on a focused Deny button opens the deny form; it never allows", async ({ page }) => {
    const check = watchConsole(page);
    await openHome(page);
    await startSession(page, "please write a file");
    await page.getByRole("button", { name: /^Deny/ }).focus();
    await page.keyboard.press("Enter");
    await expect(page.getByPlaceholder("Tell Codex what to do instead (optional)")).toBeVisible();
    await expect(page.getByText("I created")).toHaveCount(0);
    check();
  });

  test("terminal in the dock: open, resize, hide, show, close", async ({ page }) => {
    const check = watchConsole(page);
    await openHome(page);
    await startSession(page, "hello from e2e");
    await expect(page.getByText("You said:")).toBeVisible();
    await page.getByRole("button", { name: "Open in terminal" }).click();
    const dock = page.getByRole("complementary", { name: "Session panel" });
    await expect(dock.locator(".xterm-rows")).toContainText("fake codex (interactive)");
    const box = page.getByRole("textbox", { name: "Message Codex" });
    await expect(box).toBeDisabled();
    // The splitter resizes the dock from the keyboard and remembers it.
    const splitter = page.getByRole("separator", { name: "Resize session panel width" });
    const before = Number(await splitter.getAttribute("aria-valuenow"));
    await splitter.focus();
    await page.keyboard.press("ArrowLeft");
    await expect(splitter).toHaveAttribute("aria-valuenow", String(before + 16));
    // Hide keeps the process; show brings the same terminal back (the session panel stays).
    await page.getByRole("button", { name: "Hide terminal" }).first().click();
    await expect(dock.locator(".xterm")).toBeHidden();
    await expect(box).toBeDisabled();
    await page.getByRole("button", { name: "Show terminal" }).click();
    await expect(dock.locator(".xterm-rows")).toContainText("fake codex (interactive)");
    // Reload to populate the detail cache with this PTY, then hold the next detail read.
    // Closing must release the composer without waiting for the stale cache to refresh.
    await page.reload();
    await expect(dock.locator(".xterm-rows")).toContainText("fake codex (interactive)");
    const sessionId = new URL(page.url()).searchParams.get("id");
    let release!: () => void;
    const gate = new Promise<void>((resolve) => { release = resolve; });
    await page.route("**/api/sessions/" + sessionId, async (route) => {
      await gate;
      await route.continue();
    });
    try {
      let closes = 0;
      await page.route("**/api/terminals/*", (route) => {
        if (route.request().method() === "DELETE") closes++;
        return route.continue();
      });
      await page.getByRole("button", { name: "Close terminal" }).evaluate((button) => {
        (button as HTMLButtonElement).click();
        (button as HTMLButtonElement).click();
      });
      await expect(page.locator(".xterm")).toHaveCount(0);
      expect(closes).toBe(1);
      await expect(box).toBeEnabled();
      await expect(page.getByRole("button", { name: "Open in terminal" })).toBeVisible();
    } finally {
      release();
    }
    check();
  });

  test("a failed terminal close leaves the terminal usable until a successful retry", async ({ page }) => {
    await startSession(page, "terminal close failure");
    await expect(page.getByText("You said:")).toBeVisible();
    const open = page.getByRole("button", { name: "Open in terminal" });
    const close = page.getByRole("button", { name: "Close terminal" });
    const box = page.getByRole("textbox", { name: "Message Codex" });
    await open.click();
    await expect(page.locator(".xterm-rows")).toContainText("fake codex (interactive)");
    await page.route("**/api/terminals/*", (route) => route.fulfill({
      status: 503, json: { error: { code: "unavailable", message: "Temporary failure" } },
    }), { times: 1 });
    await close.click();
    await expect(page.getByText("Couldn’t close terminal")).toBeVisible();
    await expect(box).toBeDisabled();
    await expect(page.locator(".xterm")).toBeVisible();
    await close.click();
    await expect(box).toBeEnabled();
    await open.click();
    await expect(page.locator(".xterm-rows")).toContainText("fake codex (interactive)");
    await close.click();
    await expect(box).toBeEnabled();
  });

  test("plan approval switches to accept-edits", async ({ page }) => {
    await openHome(page);
    await startSession(page, "make a plan");
    await expect(page.getByText("Here's the plan")).toBeVisible();
    await page.getByRole("button", { name: "Approve without prompts" }).click();
    await expect(page.getByText("Plan approved. Starting now.")).toBeVisible();
    await expect(page.getByRole("button", { name: /Permission mode: No prompts/ })).toBeVisible();
  });

  test("AskUserQuestion card", async ({ page }) => {
    await openHome(page);
    await startSession(page, "ask me a question");
    await page.getByRole("radio", { name: /Blue/ }).click();
    await page.getByRole("button", { name: "Answer" }).click();
    await expect(page.getByText(/You picked "Blue"/)).toBeVisible();
  });

  test("stop a long answer, then reload mid-stream", async ({ page }) => {
    await openHome(page);
    await startSession(page, "be slow please");
    await expect(page.getByText("Line 3 of a deliberately slow answer.")).toBeVisible();
    await page.reload();
    // Re-attaches to the live stream after reload.
    await expect(page.getByText("Line 20 of a deliberately slow answer.")).toBeVisible();
    await page.getByRole("button", { name: "Stop Codex" }).click();
    await expect(page.getByText("Interrupted")).toBeVisible();
    await expect(page.getByRole("button", { name: "Stop Codex" })).toHaveCount(0);
  });

  test("command palette finds sessions", async ({ page }) => {
    await openHome(page);
    await page.keyboard.press("Meta+k");
    await page.getByPlaceholder(/^Search sessions/).fill("hello from e2e");
    await expect(page.getByRole("option", { name: /hello from e2e/ }).first()).toBeVisible();
  });
});

test("a delayed send acknowledgement preserves the next draft", async ({ page }) => {
  const check = watchConsole(page);
  await openHome(page);
  await startSession(page, "Start a conversation for draft preservation");
  await expect(page.getByRole("button", { name: "Copy code" })).toBeVisible();
  const box = page.getByRole("textbox", { name: "Message Codex" });
  const draft = "Next draft while the request is in flight";
  await page.route("**/api/sessions/*/messages", async (route) => {
    await box.fill(draft);
    await route.continue();
  }, { times: 1 });
  await box.fill("A follow-up with a delayed acknowledgement");
  await box.press("Enter");
  await expect(page.getByRole("button", { name: "Copy code" })).toHaveCount(2);
  await expect(page.getByRole("button", { name: "Send message" })).toBeEnabled();
  await expect(box).toHaveValue(draft);
  check();
});

test("a delayed acknowledgement cannot dismiss a newer file suggestion", async ({ page }) => {
  const check = watchConsole(page);
  await startSession(page, "First message for file suggestions");
  await expect(page.getByRole("button", { name: "Copy code" })).toBeVisible();
  const box = page.getByRole("textbox", { name: "Message Codex" });
  const option = page.getByRole("option", { name: /beta.txt/ });
  await page.route("**/api/fs/suggest?*", (route) => route.fulfill({ json: [{ path: "beta.txt", isDir: false }] }));
  const release = Promise.withResolvers<void>();
  let messages = 0;
  await page.route("**/api/sessions/*/messages", async (route) => {
    if (route.request().method() === "POST") {
      messages++;
      await release.promise;
    }
    await route.continue();
  });
  await box.fill("Review a file");
  await box.press("Enter");
  try {
    await expect.poll(() => messages).toBe(1);
    await box.fill("@beta");
    await expect(option).toBeVisible();
  } finally {
    release.resolve();
  }
  await expect(page.getByRole("button", { name: "Copy code" })).toHaveCount(2);
  await expect(option).toBeVisible();
  await box.press("Enter");
  await expect(box).toHaveValue("@beta.txt ");
  expect(messages).toBe(1);
  check();
});
