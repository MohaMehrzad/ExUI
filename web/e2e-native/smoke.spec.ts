import { existsSync, readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { expect } from "@playwright/test";
import { openHome, project, signedInTest as test, stopSession, watchConsole } from "../e2e/helpers";

// The harness selects a real Codex app-server with a disposable home and a loopback
// Responses fixture. No account, user workspace, or internet model is needed.
test("native Codex turns survive reload, resume and full-text search without duplicates", async ({ page }) => {
  test.setTimeout(100_000);
  expect(process.env.EXUI_NATIVE_E2E).toBe("1");
  const check = watchConsole(page);
  await openHome(page);
  await page.goto(`/?cwd=${encodeURIComponent(project())}`);
  const first = "Verify the local workspace";
  const again = "Repeat the local check";
  const response = "ExUI native test response";
  const box = page.getByRole("textbox", { name: "Message Codex" });
  const conversation = page.locator('section[aria-label="Conversation"]');
  const count = async (text: string, n: number) => {
    await expect(conversation.getByText(text, { exact: true })).toHaveCount(n, { timeout: 20_000 });
  };
  const settled = async (turns: number) => {
    await count(response, turns);
    await expect(page.getByRole("button", { name: "Stop Codex" })).toHaveCount(0);
    await count(first, 1);
    await count(again, turns - 1);
    const last = conversation.getByText(response, { exact: true }).last();
    await expect(last).toBeVisible();
    await expect(last).toBeInViewport({ ratio: 0.9 });
    await expect.poll(() => last.evaluate((node) => {
      const rect = node.getBoundingClientRect();
      const hit = document.elementFromPoint(rect.x + rect.width / 2, rect.y + rect.height / 2);
      return !!hit && node.contains(hit) && node.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true });
    })).toBe(true);
  };
  const effort = (level: string) => page.getByRole("button", { name: "Reasoning effort: " + level, exact: true });
  const chooseEffort = async (from: string, label: string) => {
    await effort(from).click();
    await page.getByRole("menuitem", { name: label, exact: true }).click();
    await expect(effort(label.toLowerCase())).toBeVisible();
  };
  await page.getByRole("button", { name: /^Model: / }).click();
  // Sol is a persistent native choice. Astra is reserved for a single turn.
  await page.getByRole("menuitem", { name: /6\.2[- ]Sol/i }).click();
  await chooseEffort("default", "Ultra");
  await box.fill(first);
  await page.getByRole("button", { name: "Send message" }).click();
  await page.getByRole("button", { name: "Trust and start" }).click();
  await page.waitForURL(/\/s\?id=/);
  const url = page.url();
  const id = new URL(url).searchParams.get("id");
  if (!id) throw new Error("No native thread ID in session URL");
  // Check the CLI's own saved turn contexts independently of the browser state.
  const contexts = () => {
    const dir = join(process.env.EXUI_E2E_DIR!, "codex", "sessions");
    const name = readdirSync(dir, { recursive: true, encoding: "utf8" }).find((f) => f.endsWith(id + ".jsonl"));
    if (!name) return [];
    return readFileSync(join(dir, name), "utf8").trimEnd().split("\n")
      .map((line) => JSON.parse(line))
      .filter((row) => row.type === "turn_context")
      .map((row) => [row.payload.model, row.payload.effort]);
  };
  const sol = "gpt-6.2-sol";
  await settled(1);
  await expect.poll(contexts).toEqual([[sol, "ultra"]]);
  await expect(effort("ultra")).toBeVisible();
  if (process.env.EXUI_E2E_DIR) {
    await page.screenshot({ path: join(process.env.EXUI_E2E_DIR, "native-session.png"), animations: "allow" });
  }
  await page.reload();
  await settled(1);
  await chooseEffort("ultra", "Max");

  await box.fill(again);
  await box.press("Enter");
  await settled(2);
  await expect.poll(contexts).toEqual([[sol, "ultra"], [sol, "max"]]);
  // Confirm the real transcript can be read with no live event ring to replay.
  await stopSession(page, id);
  await page.reload();
  await settled(2);
  await chooseEffort("max", "Ultra");

  // Identical input and assistant text must still represent independent turns.
  await box.fill(again);
  await box.press("Enter");
  await settled(3);
  await expect.poll(contexts).toEqual([[sol, "ultra"], [sol, "max"], [sol, "ultra"]]);
  await expect(page).toHaveURL(url);
  await stopSession(page, id);
  await page.reload();
  await settled(3);
  await expect(effort("ultra")).toBeVisible();

  await openHome(page);
  await expect(async () => {
    const search = page.getByPlaceholder(/Search sessions/);
    if (await search.isVisible()) await page.keyboard.press("Escape");
    await page.keyboard.press("ControlOrMeta+k");
    await search.fill("native test response");
    const result = page.getByRole("option").filter({ hasText: response });
    await expect(result).toHaveCount(1, { timeout: 2000 });
    await expect(result.locator("mark").first()).toBeVisible({ timeout: 2000 });
  }).toPass({ timeout: 15_000 });
  await page.getByRole("option").filter({ hasText: response }).click();
  await expect(page).toHaveURL(url);
  await settled(3);

  const file = join(project(), "exui-check.txt");
  expect(existsSync(file)).toBe(false);
  await box.fill("Create a test file in the temporary directory");
  await box.press("Enter");
  await count(response, 4);
  await expect(page.getByRole("button", { name: "Stop Codex" })).toHaveCount(0);
  expect(readFileSync(file, "utf8")).toBe("Synthetic local test\n");
  const panel = page.getByRole("complementary", { name: "Session panel" });
  await expect(panel.getByRole("button", { name: /exui-check\.txt/ })).toBeVisible();
  await page.reload();
  await expect(panel.getByRole("button", { name: /exui-check\.txt/ })).toBeVisible();
  await panel.getByRole("button", { name: "Rewind…" }).click();
  const dialog = page.getByRole("dialog", { name: "Rewind files" });
  await dialog.getByRole("radio", { name: /Create a test file/ }).check();
  await expect(dialog.getByText("exui-check.txt")).toBeVisible();
  await dialog.getByRole("button", { name: "Rewind files" }).click();
  await expect(page.getByRole("status").getByText("Files rewound")).toBeVisible();
  expect(existsSync(file)).toBe(false);

  await box.fill("Request a command for me to decline");
  await box.press("Enter");
  const card = page.getByRole("region", { name: "Codex is waiting for you" });
  await expect(card.getByText(/touch denied-sentinel/).first()).toBeVisible();
  await expect(page.getByRole("navigation", { name: "Sessions" }).getByText(first)).toBeVisible();
  await expect(conversation.locator("[data-tool-id] > button").filter({ hasText: "exui-check.txt" })).toContainText("+1");
  if (process.env.EXUI_E2E_DIR) {
    await page.screenshot({ path: join(process.env.EXUI_E2E_DIR, "native-approval.png") });
  }
  await card.getByRole("button", { name: /Deny/ }).click();
  const note = "Please do nothing instead.";
  await card.getByPlaceholder(/Tell Codex/).fill(note);
  await card.getByRole("button", { name: "Deny" }).click();
  await count(response, 5);
  await count(note, 1);
  expect(existsSync(join(project(), "denied-sentinel.txt"))).toBe(false);
  check();
});

test("the picker follows every visible model in the installed CLI catalog", async ({ page }) => {
  test.setTimeout(75_000);
  await openHome(page);
  const response = await page.request.get("/api/control/models");
  expect(response.ok()).toBe(true);
  const { models } = await response.json() as { models: { value: string; displayName: string; supportedEffortLevels: string[] }[] };
  expect(models.length).toBeGreaterThan(0);
  const picker = page.getByRole("button", { name: /^Reasoning effort:/ });
  for (const model of models) {
    await page.getByRole("button", { name: /^Model: / }).click();
    await page.getByRole("menuitem").getByText(model.displayName, { exact: true }).click();
    if (!model.supportedEffortLevels.length) {
      await expect(picker).toHaveCount(0);
      continue;
    }
    await picker.click();
    if (model.value === "gpt-6.3-astra") {
      await expect(page.getByRole("menuitem")).toHaveCount(model.supportedEffortLevels.filter((e) => ["xhigh", "ultra", "max", "persistent"].includes(e)).length);
      await expect(page.getByRole("menuitem", { name: "Medium", exact: true })).toHaveCount(0);
    } else {
      await expect(page.getByRole("menuitem")).toHaveCount(model.supportedEffortLevels.length + 1);
    }
    for (const key of ["max", "ultra", "persistent"]) {
      const label = key.charAt(0).toUpperCase() + key.slice(1);
      const item = page.getByRole("menuitem", { name: label, exact: true });
      if (model.supportedEffortLevels.includes(key)) await expect(item).toBeVisible();
      else await expect(item).toHaveCount(0);
    }
    if (model.value === "gpt-6.3-astra" && process.env.EXUI_E2E_DIR) {
      await page.screenshot({ path: join(process.env.EXUI_E2E_DIR, "astra-efforts.png"), animations: "disabled" });
    }
    await page.keyboard.press("Escape");
  }
});
