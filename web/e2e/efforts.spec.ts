import { expect, type Page } from "@playwright/test";
import { mkdtempSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { openHome, signedInTest as test, watchConsole } from "./helpers";

const astra = "gpt-6.3-astra";
const sol = "gpt-6.2-sol";
const luna = "gpt-6-luna";
const newProject = () => mkdtempSync(join(process.env.EXUI_E2E_DIR!, "effort-"));

// Scope all writes to a fresh project, leaving the suite's shared Codex defaults intact.
async function openProjectSettings(page: Page, section: "models" | "agents") {
  const dir = newProject();
  await openHome(page);
  await page.evaluate(async (path) => {
    const csrf = document.cookie.match(/exui_csrf=([^;]+)/)?.[1] ?? "";
    const response = await fetch("/api/workspaces", {
      method: "POST",
      headers: { "content-type": "application/json", "x-exui-csrf": csrf },
      body: JSON.stringify({ path }),
    });
    if (!response.ok) throw new Error(`Workspace registration failed (${response.status})`);
  }, dir);
  await page.goto(`/control?section=${section}&project=${encodeURIComponent(dir)}`);
  await page.getByRole("button", { name: "Trust this folder" }).click();
  return join(dir, ".codex");
}

test("Home offers each model's effort levels and launches Astra with Ultra", async ({ page }) => {
  const check = watchConsole(page);
  await page.goto(`/?cwd=${encodeURIComponent(newProject())}`);
  const openEfforts = async (model: string) => {
    await page.getByRole("button", { name: /^Model: / }).click();
    await page.getByRole("menuitem", { name: model, exact: true }).click();
    await page.getByRole("button", { name: "Reasoning effort: default" }).click();
    await expect(page.getByRole("menuitem", { name: "Max", exact: true })).toBeVisible();
  };
  const ultra = page.getByRole("menuitem", { name: "Ultra", exact: true });
  const persistent = page.getByRole("menuitem", { name: "Persistent", exact: true });
  await openEfforts(sol);
  await expect(persistent).toHaveCount(0);
  await ultra.click();
  await expect(page.getByRole("button", { name: "Reasoning effort: ultra" })).toBeVisible();
  await openEfforts(luna);
  await expect(ultra).toHaveCount(0);
  await expect(persistent).toHaveCount(0);
  await page.keyboard.press("Escape");
  await openEfforts(astra);
  await expect(persistent).toBeVisible();
  await ultra.click();
  await page.getByRole("textbox", { name: "Message Codex" }).fill("hello with ultra");
  await page.getByRole("button", { name: "Send message" }).click();
  const [started] = await Promise.all([
    page.waitForResponse((r) => r.request().method() === "POST" && new URL(r.url()).pathname === "/api/sessions"),
    page.getByRole("button", { name: "Trust and start" }).click(),
  ]);
  expect(started.request().postDataJSON()).toMatchObject({ options: { model: astra, effort: "ultra" } });
  expect(started.ok()).toBe(true);
  await expect(page).toHaveURL(/\/s\?id=/);
  await expect(page.getByText("You said:")).toBeVisible();
  check();
});

test("Control Center saves Ultra, then clears the incompatible override for Luna", async ({ page }) => {
  const check = watchConsole(page);
  const dir = await openProjectSettings(page, "models");
  const config = () => readFileSync(join(dir, "config.toml"), "utf8");
  await expect(page.getByRole("radio", { name: "This project" })).toBeChecked();
  const model = page.getByRole("combobox", { name: "Default model" });
  const effort = (name: string) => page.getByRole("radiogroup", { name: "Effort" }).getByRole("radio", { name, exact: true });
  await model.selectOption(astra);
  await expect(effort("Persistent")).toBeVisible();
  await effort("Ultra").click();
  await expect(effort("Ultra")).toBeChecked();
  expect(config()).toMatch(/^model_reasoning_effort\s*=\s*"ultra"/m);
  await page.reload();
  await expect(model).toHaveValue(astra);
  await expect(effort("Ultra")).toBeChecked();
  await model.selectOption(luna);
  await expect(effort("Ultra")).toHaveCount(0);
  await expect(effort("Persistent")).toHaveCount(0);
  await expect(effort("Max")).toBeVisible();
  expect(config()).toMatch(/^model\s*=\s*"gpt-6-luna"/m);
  expect(config()).not.toMatch(/^model_reasoning_effort\s*=/m);
  check();
});

test("agent editor saves an explicit Ultra effort for Sol", async ({ page }) => {
  const check = watchConsole(page);
  const dir = await openProjectSettings(page, "agents");
  await page.getByRole("button", { name: "New agent" }).click();
  const dialog = page.getByRole("dialog", { name: "New agent" });
  await dialog.getByLabel("Name").fill("Ultra Reviewer");
  await dialog.getByLabel("What is it for?").fill("Reviews code changes.");
  await dialog.getByRole("button", { name: "Create" }).click();
  await page.getByLabel("Model", { exact: true }).fill(sol);
  const effort = page.getByLabel("Reasoning effort", { exact: true });
  await effort.selectOption("ultra");
  await expect(effort.locator('option[value="persistent"]')).toHaveCount(0);
  await page.getByRole("button", { name: "Save" }).click();
  await expect(page.getByText("Saved", { exact: true })).toBeVisible();
  const file = readFileSync(join(dir, "agents/ultra-reviewer.toml"), "utf8");
  expect(file).toContain(`model = "${sol}"`);
  expect(file).toContain('model_reasoning_effort = "ultra"');
  check();
});
