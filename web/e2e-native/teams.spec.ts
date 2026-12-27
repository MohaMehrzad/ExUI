import { mkdtempSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect } from "@playwright/test";
import { openHome, project, signedInTest as test, watchConsole } from "../e2e/helpers";

function workspaceRoutes(...turns: string[]) {
  return readFileSync(join(process.env.EXUI_E2E_DIR!, "team-routes.jsonl"), "utf8").trim().split("\n")
    .map((line) => JSON.parse(line)).filter((r) => r.stage === "workspace" && turns.includes(r.which));
}

// Run against native-harness.mjs only. Both provider paths terminate in disposable fixtures.
test("a Neon team delegates to GPT, Sonnet and Opus and manages scoped evidence", async ({ page }) => {
  test.setTimeout(120_000);
  page.setDefaultTimeout(12_000);
  expect(process.env.EXUI_NATIVE_E2E).toBe("1");
  const check = watchConsole(page);
  const folder = mkdtempSync(join(project(), "teams-"));
  writeFileSync(join(folder, "README.md"), "Cedar is the example tree.");
  const astra = "gpt-6.3-astra";
  const neon = "gemini-4-neon-xhigh";
  const opus = "claude-opus-5-5-high";
  const sonnet = "claude-sonnet-5-5-medium";
  const button = (name: string | RegExp) => page.getByRole("button", { name, exact: true });
  // The role directory and memory editor open over the team configuration.
  const dialog = page.getByRole("dialog").last();
  const snapshot = async (name: string) => {
    await expect(dialog).toBeVisible();
    await expect.poll(() => dialog.evaluate((el) =>
      [el, ...el.children].every((node) => node.scrollWidth <= node.clientWidth + 1))).toBe(true);
    await page.screenshot({ path: join(process.env.EXUI_E2E_DIR!, "team-" + name + ".png"), animations: "disabled" });
  };

  await openHome(page);
  await page.goto("/?cwd=" + encodeURIComponent(folder));
  await button("Agent team").click();
  await expect(button(/^Neon XHigh/)).toBeEnabled();
  await expect(button(/^Neon XHigh/)).toHaveAttribute("aria-pressed", "true");
  await expect(page.getByLabel("Maximum specialists")).toHaveValue("6");
  await snapshot("setup");
  await button("Role directory").click();
  await page.getByLabel("Directory size").selectOption("1000");
  await snapshot("roles");
  await page.getByLabel("Find a role").fill("R1000");
  await page.getByRole("checkbox", { name: /Reliability.*R1000/ }).check();
  await button("Use selected roles").click();
  await expect(button("Remove role R1000")).toBeVisible();
  await button("Choose models").click();
  await expect(page.getByRole("checkbox", { name: /gemini-pro-orchestrator/ })).toHaveCount(0);
  for (const name of [astra, sonnet, opus]) await page.getByRole("checkbox", { name, exact: true }).check();
  await page.getByLabel("Effort for " + astra).selectOption("medium");
  await button("Use team").click();
  await expect(button(/Workspace model · .*Neon.*Default/i)).toBeVisible();
  await expect(button(/^Reasoning effort:/)).toHaveCount(0);
  await page.getByRole("textbox", { name: "Message team" }).fill("EXUI-TEAM-MIXED Check the supplied example.");
  const sent = page.waitForRequest((r) => r.method() === "POST" && new URL(r.url()).pathname === "/api/sessions");
  await button("Send message").click();
  await button("Trust and start").click();
  expect((await sent).postDataJSON().team).toEqual({
    lead: "neon", limit: 3, workers: [astra, sonnet, opus], efforts: { [astra]: "medium" }, shareMentions: false,
    workspace: { model: neon, effort: null },
  });
  await page.waitForURL(/\/s\?id=/);
  await expect(page.getByText(neon + " approved team answer for MIXED", { exact: true })).toBeVisible({ timeout: 40_000 });
  await button("Team report, Neon XHigh").click();
  await expect(dialog.getByText(/3 reports completed/)).toBeVisible();
  await expect(dialog.locator("p").filter({ hasText: "Workspace executor" }).getByText(neon, { exact: true })).toBeVisible();
  await snapshot("report");
  const timeline = dialog.locator("summary").filter({ hasText: "Call timeline" });
  await expect(timeline).toContainText("Lead 2 · Specialists 3");
  await timeline.click();
  const calls = dialog.getByRole("list", { name: "Calls in dispatch order" }).getByRole("listitem");
  await expect(calls).toHaveCount(5);
  await expect(calls.first()).toContainText(neon);
  await expect(calls.nth(1)).toContainText("Effort · medium");
  await expect(calls.nth(3)).toContainText(opus);
  await expect(calls.last()).toContainText("synthesis");
  await snapshot("timeline");
  await timeline.click();
  await button(/^Architecture 1 total/).click();
  await expect(dialog.getByText("Check the coding case")).toHaveCount(0);
  await dialog.getByText("Check the architecture case").click();
  await expect(dialog.getByText(astra + " evidence from specialist")).toBeVisible();
  await expect(dialog.getByText(/Sent · medium/)).toBeVisible();
  const vote = page.waitForResponse((r) => r.url().endsWith("/team-rating"));
  await button("Helpful").click();
  const result = await vote;
  expect(result.ok()).toBe(true);
  expect(result.request().postDataJSON()).toMatchObject({ taskId: "T1", model: astra, helpful: true });
  await button("Show all tasks").click();
  await dialog.getByText("Original workspace answer").click();
  await expect(dialog.getByText("verified workspace reply for MIXED")).toBeVisible();
  await page.setViewportSize({ width: 390, height: 844 });
  await snapshot("mobile-report");
  await dialog.getByRole("button", { name: "Close", exact: true }).click();
  await page.reload();
  await button("Team report, Neon XHigh").click();
  await dialog.getByText("Check the architecture case").click();
  await expect(button("Helpful")).toHaveAttribute("aria-pressed", "true");
  await dialog.getByRole("button", { name: "Close", exact: true }).click();

  await button("Agent team, Neon XHigh leads").click();
  await expect(page.getByLabel("Effort for " + astra)).toHaveValue("medium");
  await snapshot("mobile-setup");
  await page.setViewportSize({ width: 320, height: 568 });
  const mentions = page.getByRole("checkbox", { name: /Include text from/ });
  const changes = page.getByRole("checkbox", { name: /Share change excerpts/ });
  await mentions.check();
  await changes.check();
  await expect(button("Save team")).toBeInViewport({ ratio: 1 });
  await expect(button("Use solo")).toBeInViewport({ ratio: 1 });
  await expect(page.getByText("Mentioned file contents are included.")).toBeInViewport();
  await mentions.uncheck();
  await changes.uncheck();
  await page.setViewportSize({ width: 390, height: 844 });
  await button("Manage memory").click();
  await button("Add note").click();
  await page.getByLabel("Project fact or decision", { exact: true }).fill("Use the example tree.");
  await page.getByLabel("Source file", { exact: true }).fill("README.md");
  await page.getByRole("checkbox", { name: /Include the source/ }).check();
  await expect(button("Approve note")).toBeDisabled();
  await button("Preview source").click();
  await expect(dialog.getByText("Cedar is the example tree.")).toBeVisible();
  await page.getByRole("checkbox", { name: /I approve this version/ }).check();
  await snapshot("mobile-source");
  await button("Approve note").click();
  await expect(dialog.getByText("Approved note saved.")).toBeVisible();
  await button("Allow both accounts").click();
  await expect(dialog.getByText("Sharing with both accounts")).toBeVisible();
  await button("Stop sharing").click();
  await expect(dialog.getByText("Local notes only")).toBeVisible();
  await button("Remove").click();
  await button("Confirm removal").click();
  await expect(dialog.getByText("Note removed.")).toBeVisible();
  await dialog.getByRole("button", { name: "Close", exact: true }).click();
  await button(/^Astra 6.3/).click();
  await button("Save team").click();
  await page.getByRole("textbox", { name: "Message team" }).fill("Draft for switching back");
  await button("Agent team, Astra 6.3 leads").click();
  await expect(page.getByRole("checkbox", { name: neon })).toBeChecked();
  await button("Use solo").click();
  await expect(button("Agent team")).toBeVisible();
  await expect(button("Agent team")).toBeFocused();
  await expect(page.getByRole("textbox", { name: "Message Codex" })).toHaveValue("Draft for switching back");
  check();
});

test("Astra selected on Home survives trust cancellation and a queued send keeps its original effort", async ({ page }) => {
  test.setTimeout(90_000);
  expect(process.env.EXUI_NATIVE_E2E).toBe("1");
  const check = watchConsole(page);
  const folder = mkdtempSync(join(project(), "executor-home-"));
  const button = (name: string | RegExp) => page.getByRole("button", { name, exact: true });
  const astra = button(/Workspace model · .*6\.3[- ]Astra/i);
  const box = page.getByRole("textbox", { name: "Message team" });
  const workspace = { model: "gpt-6.3-astra", effort: "ultra" };
  const requests: unknown[] = [];
  page.on("request", (r) => {
    if (r.method() === "POST" && /\/(sessions|messages)$/.test(r.url())) requests.push(r.postDataJSON().team?.workspace);
  });
  await page.goto("/?cwd=" + encodeURIComponent(folder));
  await button("Agent team").click();
  await button(/^Astra 6.3/).click();
  await button("Use team").click();
  await button(/Workspace model · .*Neon.*Default/i).click();
  await page.getByRole("menuitem", { name: /6\.3[- ]Astra/i }).click();
  await button("Reasoning effort: xhigh").click();
  await page.getByRole("menuitem", { name: "Ultra", exact: true }).click();
  await box.fill("EXUI-TEAM-DELAY Check the example.");
  await button("Send message").click();
  await button("Cancel").click();
  await expect(astra).toBeVisible();
  await expect(button("Reasoning effort: ultra")).toBeVisible();
  expect(requests).toEqual([]);
  await button("Send message").click();
  await button("Trust and start").click();
  await page.waitForURL(/\/s\?id=/);
  await expect(astra).toBeVisible();
  await expect(button("Reasoning effort: ultra")).toBeVisible();
  await box.fill("EXUI-TEAM-QUEUED Check the next example.");
  await button("Queue message").click();
  await expect.poll(() => requests).toEqual([workspace, workspace]);
  await astra.click();
  await page.getByRole("menuitem", { name: /6\.2[- ]Sol/i }).click();
  const sol = button(/Workspace model · .*6\.2[- ]Sol/i);
  await expect(sol).toBeVisible();
  await expect(page.getByText(/approved team answer for QUEUED/)).toBeVisible({ timeout: 40_000 });
  await expect(sol).toBeVisible();
  const routes = workspaceRoutes("DELAY", "QUEUED");
  expect(routes.map((r) => [r.which, r.model])).toEqual([["DELAY", workspace.model], ["QUEUED", workspace.model]]);
  // Responses normalizes Ultra to xhigh. Read the two actual requested efforts
  // from this thread, without counting temporary specialist threads.
  const sessions = join(process.env.EXUI_E2E_DIR!, "codex", "sessions");
  const id = new URL(page.url()).searchParams.get("id")!;
  expect(id).toBeTruthy();
  await expect.poll(() => {
    const file = readdirSync(sessions, { recursive: true, encoding: "utf8" }).find((f) => f.endsWith(id + ".jsonl"));
    if (!file) return [];
    return readFileSync(join(sessions, file), "utf8").split("\n").slice(0, -1)
      .map((line) => JSON.parse(line)).filter((r) => r.type === "turn_context")
      .map(({ payload }) => ({ model: payload.model, effort: payload.effort }));
  }).toEqual([workspace, workspace]);
  expect(requests).toHaveLength(2);
  check();
});

test("team executor keeps Astra across sends and reload until explicitly changed", async ({ page }) => {
  test.setTimeout(90_000);
  page.setDefaultTimeout(12_000);
  expect(process.env.EXUI_NATIVE_E2E).toBe("1");
  const check = watchConsole(page);
  const folder = mkdtempSync(join(project(), "executor-"));
  const button = (name: string | RegExp) => page.getByRole("button", { name, exact: true });
  const defaultNeon = button(/Workspace model · .*Neon.*Default/i);
  const astra = button(/Workspace model · .*6\.3[- ]Astra/i);
  const workspace = { model: "gpt-6.3-astra", effort: "xhigh" };
  const sol = button(/Workspace model · .*6\.2[- ]Sol/i);
  const claude = button(/Workspace model · .*Sonnet.*Medium/i);
  const box = page.getByRole("textbox", { name: "Message team" });
  await openHome(page);
  await page.goto("/?cwd=" + encodeURIComponent(folder));
  await button("Agent team").click();
  await button("Use team").click();
  await expect(defaultNeon).toBeVisible();
  await expect(button(/^Reasoning effort:/)).toHaveCount(0);
  await box.fill("EXUI-TEAM-ROUTINE Check the example.");
  await button("Send message").click();
  await button("Trust and start").click();
  await expect(page.getByText(/approved team answer for ROUTINE/)).toBeVisible({ timeout: 35_000 });
  await defaultNeon.click();
  await expect(page.getByRole("menuitem", { name: /Carbon.*Medium/i })).toBeEnabled();
  await expect(page.getByRole("menuitem", { name: /Helium.*High/i })).toBeEnabled();
  await expect(page.getByRole("menuitem", { name: /Opus.*Low/i })).toBeEnabled();
  await expect(page.getByRole("menuitem", { name: /6\.1[- ]Terra/i })).toBeEnabled();
  await expect(page.getByRole("menuitem", { name: /Orchestrator/i })).toHaveCount(0);
  const astraItem = page.getByRole("menuitem", { name: /6\.3[- ]Astra/i });
  await expect(astraItem).not.toContainText("One message");
  await astraItem.click();
  await expect(button("Reasoning effort: xhigh")).toBeVisible();
  await expect(page.getByText(/stays selected until you change the executor/)).toBeVisible();
  await button("Reasoning effort: xhigh").click();
  await expect(page.getByRole("menuitem", { name: "Medium", exact: true })).toHaveCount(0);
  await page.keyboard.press("Escape");
  const sendWithAstra = async (turn: string) => {
    await box.fill("EXUI-TEAM-" + turn + " Check the cross-module race.");
    const sent = page.waitForRequest((r) => r.method() === "POST" && r.url().endsWith("/messages"));
    await button("Send message").click();
    expect((await sent).postDataJSON().team.workspace).toEqual(workspace);
    await expect(astra).toBeVisible();
    await expect(page.getByText("approved team answer for " + turn)).toBeVisible({ timeout: 35_000 });
    await expect(button("Reasoning effort: xhigh")).toBeVisible();
  };
  await sendWithAstra("HARD");
  await sendWithAstra("CONTINUE");
  await page.screenshot({ path: join(process.env.EXUI_E2E_DIR!, "executor-astra.png"), animations: "disabled" });
  await page.emulateMedia({ colorScheme: "dark" });
  await page.setViewportSize({ width: 390, height: 844 });
  await page.reload();
  await expect(astra).toBeVisible();
  await expect(button("Reasoning effort: xhigh")).toBeVisible();
  await expect(page.getByText(/approved team answer for CONTINUE/)).toBeVisible();
  await page.screenshot({ path: join(process.env.EXUI_E2E_DIR!, "executor-restored.png"), animations: "disabled" });
  await sendWithAstra("RESTORED");
  await astra.click();
  const picker = page.getByRole("menu");
  await expect(picker).toBeVisible();
  await expect(picker.getByText("GPT · Codex")).toBeAttached();
  await expect(picker.getByText("Claude · Antigravity")).toBeAttached();
  expect(await picker.getByRole("menuitem").evaluateAll(items =>
    items.every(el => el.scrollHeight <= el.clientHeight + 1 && el.scrollWidth <= el.clientWidth + 1))).toBe(true);
  await page.screenshot({ path: join(process.env.EXUI_E2E_DIR!, "executor-list.png"), animations: "disabled" });
  await page.keyboard.press("End");
  await expect(picker.getByRole("menuitem").last()).toBeInViewport();
  await page.keyboard.press("Escape");
  await page.setViewportSize({ width: 1280, height: 820 });
  await astra.click();
  await page.getByRole("menuitem", { name: /Use default.*Neon XHigh/i }).click();
  await expect(defaultNeon).toBeVisible();
  await expect(button(/^Reasoning effort:/)).toHaveCount(0);
  await box.fill("EXUI-TEAM-ACTION Make the sample change.");
  await button("Send message").click();
  await expect(page.getByText(/approved team answer for ACTION/)).toBeVisible({ timeout: 35_000 });
  const routes = workspaceRoutes("HARD", "CONTINUE", "RESTORED", "ACTION");
  expect(routes.map((r) => [r.which, r.model, r.effort])).toEqual([
    ["HARD", workspace.model, workspace.effort],
    ["CONTINUE", workspace.model, workspace.effort],
    ["RESTORED", workspace.model, workspace.effort],
    ["ACTION", "gemini-4-neon-xhigh", null],
  ]);
  await page.reload();
  await expect(button("Review")).toBeVisible();
  await expect(page.getByText(/Model metadata .* not found/)).toHaveCount(0);

  await defaultNeon.click();
  await page.getByRole("menuitem", { name: /Sonnet.*Medium/i }).click();
  await expect(claude).toBeVisible();
  await expect(button(/^Reasoning effort:/)).toHaveCount(0);
  const panel = page.waitForRequest((r) => r.method() === "POST" && r.url().endsWith("/messages"));
  await button("Review").click();
  expect((await panel).postDataJSON().team).toEqual({
    lead: "neon", limit: 1, workers: [], shareMentions: false, workspaceOnly: true,
    workspace: { model: "claude-sonnet-5-5-medium", effort: null },
  });
  await expect(page.getByText("local direct reply for PANEL", { exact: true })).toBeVisible({ timeout: 35_000 });
  await expect(page.getByText("· Direct", { exact: true })).toBeVisible();

  await claude.click();
  await page.getByRole("menuitem", { name: /6\.2[- ]Sol/i }).click();
  await expect(sol).toBeVisible();
  await button("Reasoning effort: medium").click();
  await page.getByRole("menuitem", { name: "Low", exact: true }).click();
  await expect(button("Reasoning effort: low")).toBeVisible();
  await page.reload();
  await expect(button("Reasoning effort: low")).toBeVisible();
  await box.fill("EXUI-TEAM-EXPLICITSOL Check the result.");
  const explicit = page.waitForRequest((r) => r.method() === "POST" && r.url().endsWith("/messages"));
  await button("Send message").click();
  expect((await explicit).postDataJSON().team.workspace).toEqual({ model: "gpt-6.2-sol", effort: "low" });
  await expect(page.getByText(/approved team answer for EXPLICITSOL/)).toBeVisible({ timeout: 35_000 });
  await sol.click();
  await page.getByRole("menuitem", { name: /Use default.*Neon XHigh/i }).click();
  await expect(defaultNeon).toBeVisible();
  check();
});
