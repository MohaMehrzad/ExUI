import { mkdtempSync, readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { expect } from "@playwright/test";
import { project, signedInTest as test, stopSession, watchConsole } from "../e2e/helpers";

test("Ask Codex keeps solo Astra through sends and reload until an explicit switch to Neon", async ({ page }) => {
  test.setTimeout(110_000);
  const check = watchConsole(page);
  const dir = process.env.EXUI_E2E_DIR!;
  const folder = mkdtempSync(join(project(), "solo-"));
  const neon = "gemini-4-neon-xhigh";
  const model = page.getByRole("button", { name: /^Model: / });
  const box = page.getByRole("textbox", { name: "Message Codex" });
  const menu = page.getByRole("menu");
  const item = (name: RegExp) => menu.getByRole("menuitem", { name });
  const send = async (which: string, expected: string) => {
    await expect(page.getByRole("button", { name: "Agent team", exact: true })).toBeVisible();
    await box.fill("EXUI-TEAM-" + which + " Verify this example in the current project.");
    const sent = page.waitForRequest((r) => r.method() === "POST" && /\/(sessions|messages)$/.test(r.url()));
    await page.getByRole("button", { name: "Send message" }).click();
    if (which === "SOLOFIRST") await page.getByRole("button", { name: "Trust and start" }).click();
    const request = (await sent).postDataJSON();
    if (expected === "gpt-6.3-astra") {
      expect(request.team.workspace.effort).toBe("ultra");
      await expect(model).toContainText(/Astra/i);
    }
    if (expected === "gpt-6.2-sol") expect(request.team).toBeUndefined();
    else expect(request.team).toMatchObject({ directChat: true, workspaceOnly: true, workers: [], shareMentions: false, workspace: { model: expected } });
    await expect(page.getByText("local direct reply for " + which, { exact: true })).toBeVisible({ timeout: 25_000 });
    await expect(page.getByRole("button", { name: "Stop Codex" })).toHaveCount(0);
  };
  await page.emulateMedia({ colorScheme: "dark" });
  await page.goto("/?cwd=" + encodeURIComponent(folder));
  await expect(model).toHaveText("Neon XHigh · Default");
  await expect(page.getByRole("button", { name: /^Reasoning effort/ })).toHaveCount(0);
  await send("SOLOFIRST", neon);
  const id = new URL(page.url()).searchParams.get("id")!;
  await stopSession(page, id);
  await page.reload();
  await expect(model).toHaveText("Neon XHigh · Default");
  await expect(box).toHaveAttribute("placeholder", "Ask Antigravity…");
  await page.screenshot({ path: join(dir, "solo-chat.png"), animations: "disabled" });
  await model.click();
  await expect(item(/Gemini Neon.*XHigh/i)).toBeVisible();
  await expect(item(/Sonnet.*Medium/i)).toBeVisible();
  await expect(item(/6\.3[- ]Astra/i)).toBeVisible();
  await expect(item(/Orchestrator/)).toHaveCount(0);
  await page.screenshot({ path: join(dir, "solo-picker.png"), animations: "disabled" });
  await page.keyboard.press("Escape");
  await send("SOLOSECOND", neon);
  await model.click();
  await item(/6\.3[- ]Astra/i).click();
  await page.getByRole("button", { name: "Reasoning effort: xhigh" }).click();
  await page.getByRole("menuitem", { name: "Ultra", exact: true }).click();
  await send("SOLOHARD", "gpt-6.3-astra");
  await expect(model).toContainText(/Astra/i);
  await expect(page.getByRole("button", { name: "Reasoning effort: ultra" })).toBeVisible();
  await send("SOLOAGAIN", "gpt-6.3-astra");
  await page.reload();
  await expect(model).toContainText(/Astra/i);
  await expect(page.getByRole("button", { name: "Reasoning effort: ultra" })).toBeVisible();
  await send("SOLORESTORED", "gpt-6.3-astra");
  await model.click();
  await expect(item(/6\.3[- ]Astra/i)).not.toContainText("One message");
  await item(/Use default.*Neon XHigh/).click();
  await expect(model).toHaveText("Neon XHigh · Default");
  await send("SOLORETURN", neon);
  await model.click();
  await item(/Sonnet.*Medium/i).click();
  await page.reload();
  await expect(model).toContainText("Sonnet");
  await send("SOLOCLAUDE", "claude-sonnet-5-5-medium");
  await model.click();
  await item(/6\.2[- ]Sol/i).click();
  await expect(model).toContainText("Sol");
  await send("SOLOGPT", "gpt-6.2-sol");
  await model.click();
  await item(/Use default.*Neon XHigh/).click();
  await page.reload();
  await expect(model).toHaveText("Neon XHigh · Default");
  await page.setViewportSize({ width: 390, height: 844 });
  await model.click();
  await expect(item(/Gemini Neon.*XHigh/i)).toBeInViewport();
  await page.screenshot({ path: join(dir, "solo-mobile.png"), animations: "disabled" });
  await page.keyboard.press("End");
  await expect(menu.getByRole("menuitem").last()).toBeInViewport();
  const rows = readFileSync(join(dir, "team-routes.jsonl"), "utf8").trim().split("\n")
    .map((line) => JSON.parse(line)).filter((r) => r.which.startsWith("SOLO"));
  expect(rows.map((r) => [r.which, r.stage, r.model])).toEqual([
    ["SOLOFIRST", "workspace", neon], ["SOLOSECOND", "workspace", neon],
    ["SOLOHARD", "workspace", "gpt-6.3-astra"], ["SOLOAGAIN", "workspace", "gpt-6.3-astra"],
    ["SOLORESTORED", "workspace", "gpt-6.3-astra"], ["SOLORETURN", "workspace", neon],
    ["SOLOCLAUDE", "workspace", "claude-sonnet-5-5-medium"], ["SOLOGPT", "workspace", "gpt-6.2-sol"],
  ]);
  // After stop + resume, Antigravity natively reloads the same ACP session ID via session/load.
  expect(rows[1].loadedExisting).toBe(true);
  expect(rows[1].sessionId).toBe(rows[0].sessionId);
  // Switching Neon -> Astra (Codex) passes cross-engine continuity from Antigravity.
  expect(rows[2].hasContinuity).toBe(true);
  // Codex 0.179 records Ultra as the requested effort and transmits xhigh
  // to Responses. Check both ends of the adapter (docs/PROTOCOL.md).
  const sessions = join(dir, "codex", "sessions");
  const file = readdirSync(sessions, { recursive: true, encoding: "utf8" }).find((f) => f.endsWith(id + ".jsonl"))!;
  const contexts = readFileSync(join(sessions, file), "utf8").trim().split("\n")
    .map((line) => JSON.parse(line)).filter((r) => r.type === "turn_context");
  expect(contexts.filter((r) => r.payload.model === "gpt-6.3-astra" && r.payload.effort === "ultra")).toHaveLength(3);
  expect(rows.slice(2, 5).map((row) => row.effort)).toEqual(["xhigh", "xhigh", "xhigh"]);
  // Returning Astra -> Neon delivers GPT's turn continuity into the persistent ACP session.
  expect(rows[5].hasContinuity).toBe(true);
  expect(rows[5].sawPriorGpt).toBe(true);
  // Switching Neon -> Claude Sonnet reuses the exact same live ACP process & session natively.
  expect(rows[6].pid).toBe(rows[5].pid);
  expect(rows[6].sessionId).toBe(rows[5].sessionId);
  expect(rows[6].hasContinuity).toBe(false);
  // Switching Claude Sonnet -> GPT Sol delivers Antigravity's turns via cross-engine continuity.
  expect(rows[7].hasContinuity).toBe(true);
  check();
});

test("solo Astra XHigh carries from Home to a new chat and survives stop and resume", async ({ page }) => {
  test.setTimeout(80_000);
  const check = watchConsole(page);
  const folder = mkdtempSync(join(project(), "astra-home-"));
  const button = (name: string | RegExp) => page.getByRole("button", { name, exact: true });
  const model = button(/^Model: /);
  const box = page.getByRole("textbox", { name: "Message Codex" });
  const sent: unknown[] = [];
  page.on("request", (r) => {
    if (r.method() === "POST" && /\/(sessions|messages)$/.test(r.url())) sent.push(r.postDataJSON().team);
  });
  await page.goto("/?cwd=" + encodeURIComponent(folder));
  await model.click();
  await page.getByRole("menuitem", { name: /6\.3[- ]Astra/i }).click();
  await box.fill("EXUI-TEAM-HOMEFIRST Verify this example.");
  await button("Send message").click();
  await button("Cancel").click();
  await expect(model).toContainText(/Astra/i);
  await expect(button("Reasoning effort: xhigh")).toBeVisible();
  expect(sent).toHaveLength(0);
  await button("Send message").click();
  await button("Trust and start").click();
  await page.waitForURL(/\/s\?id=/);
  await expect(page.getByText("local direct reply for HOMEFIRST", { exact: true })).toBeVisible({ timeout: 25_000 });
  await expect(model).toContainText(/Astra/i);
  const id = new URL(page.url()).searchParams.get("id")!;
  await stopSession(page, id);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.reload();
  await expect(model).toContainText(/Astra/i);
  await expect(button("Reasoning effort: xhigh")).toBeVisible();
  await box.fill("EXUI-TEAM-HOMESECOND Check the next example.");
  await button("Send message").click();
  await expect(page.getByText("local direct reply for HOMESECOND", { exact: true })).toBeVisible({ timeout: 25_000 });
  await expect(model).toContainText(/Astra/i);
  const astra = expect.objectContaining({ directChat: true, workspace: { model: "gpt-6.3-astra", effort: "xhigh" } });
  expect(sent).toEqual([astra, astra]);
  check();
});
