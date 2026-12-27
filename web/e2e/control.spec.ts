import { expect, test, type Page } from "@playwright/test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { project, signIn, watchConsole } from "./helpers";

const codexDir = () => join(process.env.EXUI_E2E_DIR!, "codex");

/** Registers the sandbox project folder as a workspace (what opening it in ExUI does). */
async function addProject(page: Page) {
  await page.evaluate(async (path) => {
    const csrf = document.cookie.match(/exui_csrf=([^;]+)/)?.[1] ?? "";
    await fetch("/api/workspaces", { method: "POST", headers: { "content-type": "application/json", "x-exui-csrf": csrf }, body: JSON.stringify({ path }) });
  }, project());
}

const at = (section: string, withProject = false) => `/control?section=${section}${withProject ? `&project=${encodeURIComponent(project())}` : ""}`;

test.describe("control center", () => {
  test("view-only Background uses the allowed Stop action", async ({ page }) => {
    await signIn(page);
    await page.route("**/api/auth/me", async (route) => {
      const response = await route.fetch();
      const me = await response.json();
      await route.fulfill({ response, json: { ...me, viewOnly: true, remote: true, can: ["read", "stop"] } });
    });
    await page.route("**/api/control/background", (route) => route.fulfill({ json: [
      { id: "test", sessionId: "test", name: "Background test", kind: "live", state: "running" },
    ] }));
    await page.goto(at("background"));
    await page.getByRole("button", { name: "More for Background test" }).click();
    await expect(page.getByRole("menuitem", { name: /Remove/ })).toHaveCount(0);
    const stopped = page.waitForResponse((r) => r.request().method() === "POST" && r.url().endsWith("/api/sessions/test/stop"));
    await page.getByRole("menuitem", { name: "Stop" }).click();
    expect((await stopped).status()).toBe(204);
  });

  test("permissions: add a rule, then undo it", async ({ page }) => {
    const check = watchConsole(page);
    await signIn(page);
    await page.goto(at("permissions"));
    await expect(page.getByRole("heading", { name: "Permissions" })).toBeVisible();
    await page.getByRole("button", { name: "Add rule" }).first().click();
    const dialog = page.getByRole("dialog", { name: "Add a permission rule" });
    await dialog.getByLabel("Command", { exact: true }).fill("git status");
    const preview = 'prefix_rule(pattern=["git", "status"], decision="prompt")';
    await expect(dialog.getByText(preview)).toBeVisible();
    await dialog.getByRole("button", { name: "Add rule" }).click();
    await expect(dialog).toBeHidden();
    const rule = () => readFileSync(join(codexDir(), "rules/git-status.rules"), "utf8");
    expect(rule().trim()).toBe(preview);
    await page.getByRole("status").getByRole("button", { name: "Undo" }).click();
    await expect(page.getByText("Rule removed")).toBeVisible();
    expect(rule()).not.toContain("prefix_rule(");
    await page.getByRole("button", { name: "Add rule" }).first().click();
    await dialog.getByLabel("Command", { exact: true }).fill("git status");
    await dialog.getByRole("radio", { name: "Deny" }).click();
    await dialog.getByRole("button", { name: "Add rule" }).click();
    await expect(dialog).toBeHidden();
    expect(rule().trim()).toBe(preview.replace("prompt", "forbidden"));
    check();
  });

  test("model: change effort and see it saved", async ({ page }) => {
    const check = watchConsole(page);
    await signIn(page);
    await page.goto(at("models"));
    await page.getByRole("radiogroup", { name: "Effort" }).getByRole("radio", { name: "High", exact: true }).click();
    await expect(page.getByText("Effort set to high")).toBeVisible();
    await expect(page.getByRole("radiogroup", { name: "Effort" }).getByRole("radio", { name: "High", exact: true })).toHaveAttribute("aria-checked", "true");
    expect(readFileSync(join(codexDir(), "config.toml"), "utf8")).toMatch(/^model_reasoning_effort\s*=\s*"high"/m);
    check();
  });

  test("agents: create, edit with the form, keep the file intact", async ({ page }) => {
    const check = watchConsole(page);
    await signIn(page);
    await page.goto(at("agents"));
    await page.getByRole("button", { name: "New agent" }).click();
    const dialog = page.getByRole("dialog", { name: "New agent" });
    await dialog.getByLabel("Name").fill("Code Reviewer");
    await dialog.getByLabel("What is it for?").fill("Reviews code after changes.");
    await dialog.getByRole("button", { name: "Create" }).click();
    await expect(page.getByRole("heading", { name: "code-reviewer" })).toBeVisible();
    await page.getByLabel("Model", { exact: true }).fill("local-test-model");
    await page.getByRole("button", { name: "Save" }).click();
    await expect(page.getByText("Saved", { exact: true })).toBeVisible();
    const file = readFileSync(join(codexDir(), "agents/code-reviewer.toml"), "utf8");
    expect(file).toContain('name = "code-reviewer"');
    expect(file).toContain('model = "local-test-model"');
    expect(file).toContain("Reviews code after changes.");
    await page.getByRole("button", { name: "Back" }).click();
    await expect(page.getByRole("button", { name: /code-reviewer/ })).toBeVisible();
    check();
  });

  test("mcp: add with a connection test, then turn off in the original scope", async ({ page }) => {
    const check = watchConsole(page);
    await signIn(page);
    await addProject(page);
    await page.goto(at("mcp", true));
    // Reading a project's setup starts Codex in it: an untrusted folder asks first
    // (another spec may already have trusted the shared sandbox project).
    const trust = page.getByRole("button", { name: "Trust this folder" });
    const add = page.getByRole("button", { name: "Add server" }).first();
    await expect(trust.or(add)).toBeVisible();
    if (await trust.isVisible()) await trust.click();
    await add.click();
    const dialog = page.getByRole("dialog", { name: "Add an MCP server" });
    await dialog.getByLabel("Name").fill("echo");
    await dialog.getByLabel("Command").fill("/bin/cat");
    await dialog.getByRole("button", { name: "Test connection" }).click();
    await expect(dialog.getByText("Connected · 2 tools")).toBeVisible();
    await dialog.getByRole("radio", { name: "All my projects" }).click();
    await dialog.getByRole("button", { name: "Add server" }).click();
    await expect(page.getByText("Connected · 2 tools")).toBeVisible();
    await page.getByRole("switch", { name: "Use echo in all projects" }).click();
    await expect(page.getByText("Off for all projects")).toBeVisible();
    check();
  });

  test("plugins: install from the catalog as a job", async ({ page }) => {
    const check = watchConsole(page);
    await signIn(page);
    await page.goto("/control?section=plugins&tab=browse");
    await page.getByRole("button", { name: "Install" }).first().click();
    const dialog = page.getByRole("dialog", { name: /^Install / });
    await dialog.getByRole("button", { name: "Install" }).click();
    await expect(dialog.getByText(/— done/)).toBeVisible();
    await dialog.getByRole("button", { name: "Done" }).click();
    await page.getByRole("radio", { name: "Installed" }).click();
    await expect(page.getByRole("switch", { name: /enabled$/ }).first()).toBeVisible();
    check();
  });

  test("slash commands open the matching page", async ({ page }) => {
    await signIn(page);
    const box = page.getByRole("textbox", { name: "Message Codex" });
    await box.fill("/permissions");
    await box.press("Enter");
    await expect(page).toHaveURL(/section=permissions/);
    // The page itself, or — for a folder that isn't trusted yet — the trust prompt in its place.
    await expect(page.getByRole("heading", { name: /^(Permissions|Trust .* first\?)$/ })).toBeVisible();
  });

  test("appearance: glass, code size and single-letter keys apply at once and survive a reload", async ({ page }) => {
    const check = watchConsole(page);
    await signIn(page);
    await page.goto(at("appearance"));
    await page.getByRole("radiogroup", { name: "Code size" }).getByRole("radio", { name: "Large", exact: true }).click();
    await page.getByRole("radiogroup", { name: "Glass" }).getByRole("radio", { name: "Solid" }).click();
    await page.getByRole("switch", { name: "Single-letter shortcuts" }).click();
    const prefs = () => page.evaluate(() => ({ codeSize: document.documentElement.dataset.codeSize, glass: document.documentElement.dataset.glass }));
    expect(await prefs()).toEqual({ codeSize: "l", glass: "solid" });
    // The pre-paint script reads them back before the page renders.
    await page.reload();
    expect(await prefs()).toEqual({ codeSize: "l", glass: "solid" });
    await expect(page.getByRole("switch", { name: "Single-letter shortcuts" })).toHaveAttribute("aria-checked", "false");
    check();
  });

  test("old settings links land in the Control Center", async ({ page }) => {
    await signIn(page);
    await page.goto("/settings?tab=devices");
    await expect(page).toHaveURL(/section=devices/);
    await expect(page.getByRole("heading", { name: "Devices", exact: true })).toBeVisible();
  });
});
