import { expect } from "@playwright/test";
import { join } from "node:path";
import { randomUUID } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { project, root, signedInTest as test, startSession, watchConsole } from "./helpers";

test("refused attachments are recoverable without overwriting the next draft", async ({ page }) => {
  await startSession(page, "check delivery recovery");
  const box = page.getByRole("textbox", { name: "Message Codex" });
  const send = page.getByRole("button", { name: "Send message" });
  await expect(send).toBeVisible();
  await box.fill("simulate refusal before echo");
  await page.locator("input[type='file']").setInputFiles(join(root, "web/public/icon-192.png"));
  const image = page.getByAltText("Attachment 1", { exact: true });
  await expect(image).toBeVisible();
  await send.click();
  await expect(box).toHaveValue("");
  await box.fill("my next idea");
  const restore = page.getByRole("button", { name: "Restore draft" });
  await expect(restore).toBeDisabled();
  await expect(page.getByRole("region", { name: "Conversation" })).not.toContainText("simulate refusal");
  await expect(box).toHaveValue("my next idea");
  await box.clear();
  await restore.click();
  await expect(box).toHaveValue("simulate refusal before echo");
  await expect(image).toBeVisible();
  await expect(restore).toHaveCount(0);
});

test("a failed refresh keeps the cached messages visible and retry removes rolled-back records", async ({ page }) => {
  let mode: "original" | "failed" = "original";
  await startSession(page, "verify cached chat refresh");
  const conversation = page.getByRole("region", { name: "Conversation" });
  await expect(conversation).toContainText("You said:");
  const url = page.url();
  const id = new URL(url).searchParams.get("id");
  await page.route(`**/api/sessions/${id}/messages**`, async (route) => {
    if (mode === "failed" && !await page.evaluate(() => Reflect.get(window, "manualRetry"))) return route.fulfill({ status: 503, json: { error: { message: "Synthetic temporary outage" } } });
    const response = await route.fetch();
    const data = await response.json();
    if (mode === "original") {
      data.records.push({ uuid: "rolled", type: "user", message: { role: "user", content: "later removed instruction" } });
      data.total++;
    }
    await route.fulfill({ response, json: data });
  });
  await page.reload();
  await expect(conversation).toContainText("later removed instruction");
  await page.getByRole("button", { name: "New session", exact: true }).first().click();
  await expect(page).not.toHaveURL(url);
  mode = "failed";
  await page.goBack();
  await expect(conversation.getByRole("alert")).toContainText("Synthetic temporary outage");
  await expect(conversation).toContainText("later removed instruction");
  // A watcher may refresh just before the button click. Only the click
  // ends the simulated outage, so this specifically exercises manual retry.
  await conversation.getByRole("button", { name: "Try again" }).evaluate((button) => {
    button.addEventListener("click", () => Reflect.set(window, "manualRetry", true), { capture: true });
  });
  await conversation.getByRole("button", { name: "Try again" }).click();
  await expect(conversation.getByRole("alert")).toHaveCount(0);
  await expect(conversation).toContainText("verify cached chat refresh");
  await expect(conversation).not.toContainText("later removed instruction");
});

test("reopening an active stream continues from its snapshot without repeating any lines", async ({ page }) => {
  const check = watchConsole(page);
  await startSession(page, "a slow response for stream reconciliation");
  const url = page.url();
  const conversation = page.getByRole("region", { name: "Conversation" });
  await expect(conversation).toContainText("Line 3 of a deliberately");
  await page.getByRole("button", { name: "New session", exact: true }).first().click();
  await expect(page).not.toHaveURL(url);
  const id = new URL(url).searchParams.get("id");
  await expect.poll(async () => {
    const detail = await (await page.request.get(`/api/sessions/${id}`)).json();
    return (detail.snapshot?.inflight ?? []).map((m: { event?: { delta?: { text?: string } } }) => m.event?.delta?.text ?? "").join("").includes("Line 12");
  }).toBe(true);
  await page.goBack();
  await expect(conversation).toContainText("Line 20 of a deliberately");
  const lines = await conversation.innerText();
  const numbers = Array.from(lines.matchAll(/Line (\d+) of a deliberately/g), (m) => Number(m[1]));
  expect(numbers.length).toBeGreaterThanOrEqual(20);
  expect(numbers).toEqual(Array.from({ length: numbers.length }, (_, i) => i + 1));
  await expect(page.getByRole("button", { name: "Stop Codex" })).toBeVisible();
  check();
});

function historyFixture(count: number, damaged = false) {
  const id = randomUUID();
  const dir = join(process.env.EXUI_E2E_DIR!, "data", "agy-sessions", "exui");
  mkdirSync(dir, { recursive: true });
  const file = join(dir, id + ".jsonl");
  const rows = Array.from({ length: count }, (_, i) => JSON.stringify({
    sessionId: id, cwd: project(), entrypoint: "antigravity", type: "user", turnId: "u" + i,
    uuid: "u" + i, parentUuid: i ? "u" + (i - 1) : null, timestamp: new Date().toISOString(),
    message: { role: "user", content: [{ type: "text", text: "saved prompt number " + i }] },
  }));
  if (damaged) rows.push(JSON.stringify({
    sessionId: id, cwd: project(), entrypoint: "antigravity", type: "assistant", uuid: "orphan", parentUuid: "missing",
    message: { role: "assistant", content: [{ type: "text", text: "orphan beyond the gap" }] },
  }));
  const bytes = rows.join("\n") + "\n";
  writeFileSync(file, bytes, { flag: "wx" });
  return { id, file, bytes, rows };
}

test("a damaged chat shows the intact messages and warns on screen and in the download", async ({ page }) => {
  const check = watchConsole(page);
  const { id, file, bytes } = historyFixture(3, true);
  await page.goto("/s?id=" + id);
  const conversation = page.getByRole("region", { name: "Conversation" });
  await expect(conversation.getByRole("alert")).toContainText("missing a message");
  await expect(conversation).toContainText("saved prompt number 2");
  await expect(conversation).not.toContainText("orphan beyond");
  const { markdown } = await (await page.request.get(`/api/sessions/${id}/export`)).json();
  expect(markdown).toContain("missing a message");
  expect(markdown).toContain("saved prompt number 0");
  expect(markdown).not.toContain("orphan beyond");
  expect(readFileSync(file,"utf8")).toBe(bytes);
  check();
});

test("leaving Changes cancels its pending bulk history load", async ({ page }) => {
  const { id } = historyFixture(520);
  const url = `**/api/sessions/${id}/messages**`;
  const waiting = Promise.withResolvers<void>();
  let earlier = 0;
  await page.route(url, async (route) => {
    if (new URL(route.request().url()).searchParams.has("before")) {
      earlier++;
      await waiting.promise;
    }
    await route.continue();
  });
  await page.goto("/s?id=" + id);
  const panel = page.getByRole("complementary", { name: "Session panel" });
  await panel.getByRole("tab", { name: /^Changes/ }).click();
  try {
    const aborted = page.waitForEvent("requestfailed", (r) => r.url().includes("/messages?") && r.url().includes("before="));
    await panel.getByRole("button", { name: "Load all" }).click();
    await expect.poll(() => earlier).toBe(1);
    await panel.getByRole("tab", { name: /^Context/ }).click();
    waiting.resolve();
    await aborted;
    await expect(panel.getByRole("tab", { name: /^Context/ })).toHaveAttribute("aria-selected", "true");
    expect(earlier).toBe(1);
  } finally {
    waiting.resolve();
  }
});

test("loading older messages after a rollback replaces the obsolete branch", async ({ page }) => {
  const { id, file, rows } = historyFixture(300);
  let reset = false;
  await page.route(`**/api/sessions/${id}/messages**`, async (route) => {
    if (!new URL(route.request().url()).searchParams.has("before")) return route.continue();
    writeFileSync(file, rows.slice(0,100).join("\n") + "\n");
    const response = await route.fetch();
    reset = (await response.json()).cursorReset === true;
    await route.fulfill({ response });
  });
  await page.goto("/s?id=" + id);
  const conversation = page.getByRole("region", { name: "Conversation" });
  await expect(conversation).toContainText("saved prompt number 299");
  const panel = page.getByRole("complementary", { name: "Session panel" });
  await panel.getByRole("tab", { name: /^Changes/ }).click();
  await panel.getByRole("button", { name: "Load all" }).click();
  await expect.poll(() => reset).toBe(true);
  await expect(conversation).toContainText("saved prompt number 99");
  await expect(conversation).not.toContainText("saved prompt number 299");
  await expect(panel.getByRole("button", { name: "Load all" })).toHaveCount(0);
});
