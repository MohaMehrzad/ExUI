import { expect, type Page } from "@playwright/test";
import { mkdtempSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { openHome, signedInTest as test, startSession, stopSession, watchConsole } from "./helpers";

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
  await page.reload();
  await expect(page.getByRole("button", { name: /^Model: / })).toContainText(astra);
  await expect(page.getByRole("button", { name: "Reasoning effort: ultra" })).toBeVisible();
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
  await page.reload();
  await expect(page.getByRole("button", { name: /^Model: / })).toContainText(astra);
  await expect(page.getByRole("button", { name: "Reasoning effort: ultra" })).toBeVisible();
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

test("a stopped chat sends the selected model, effort and permissions through every shortcut", async ({ page }) => {
  await startSession(page, "please write a file");
  await page.getByRole("button", { name: /^Allow/ }).first().click();
  await expect(page.getByText("I created")).toBeVisible();
  const id = new URL(page.url()).searchParams.get("id")!;
  const session = "/api/sessions/" + id;
  await stopSession(page, id);
  await expect.poll(async () => (await (await page.request.get(session)).json()).snapshot).toBeNull();
  await page.evaluate(({ id, sol }) => localStorage.setItem("exui-solo-model-v1:" + id, sol), { id, sol });
  await page.route("**/api/control/agent-team", async (route) => {
    const response = await route.fetch();
    const data = await response.json();
    data.google = { installed: true, error: null, limits: [], claudeLimits: [], models: [{ displayName: "Neon XHigh", value: "gemini-4-neon-xhigh" }] };
    await route.fulfill({ response, json: data });
  });
  await page.route("**" + session, async (route) => {
    const response = await route.fetch();
    const data = await response.json();
    if (data.summary) data.summary.model = "gpt-5";
    await route.fulfill({ response, json: data });
  });
  await page.reload();
  const model = page.getByRole("button", { name: /^Model: / });
  await expect(model).toContainText(sol);
  await page.getByRole("button", { name: /^Reasoning effort:/ }).click();
  await page.getByRole("menuitem", { name: "High", exact: true }).click();
  await expect(page.getByRole("button", { name: "Reasoning effort: high" })).toBeVisible();
  await page.reload();
  await expect(model).toContainText(sol);
  await expect(page.getByRole("button", { name: "Reasoning effort: high" })).toBeVisible();
  const mode = page.getByRole("button", { name: /^Permission mode:/ });
  await mode.click();
  await page.getByRole("menuitem", { name: /Read-only/ }).click();
  await expect(mode).toContainText("Read-only");
  const sent: { options?: unknown; team?: unknown }[] = [];
  for (const action of ["messages", "fork"]) {
    await page.route("**" + session + "/" + action, async (route) => {
      if (route.request().method() !== "POST") return route.continue();
      sent.push(route.request().postDataJSON());
      await route.fulfill({ status: 409, json: { error: { code: "fixture", message: "Stopped by test" } } });
    });
  }
  const panel = page.getByRole("complementary", { name: "Session panel" });
  await panel.getByRole("tab", { name: /^Changes/ }).click();
  for (const name of ["Review", "Commit", "Open a pull request"]) {
    await panel.getByRole("button", { name, exact: true }).click();
  }
  await page.getByRole("textbox", { name: "Message Codex" }).fill("Ordinary send");
  await page.getByRole("button", { name: "Send message" }).click();
  await page.getByRole("button", { name: "Session actions" }).click();
  await page.getByRole("menuitem", { name: "Fork conversation" }).click();
  await expect.poll(() => sent.length).toBe(5);
  for (const body of sent) {
    expect(body.options).toMatchObject({ permissionMode: "dontAsk", model: sol, effort: "high" });
    expect(body.team).toBeUndefined();
  }
  expect((await (await page.request.get(session)).json()).snapshot).toBeNull();
});

test("a delayed Codex catalog cannot launch a saved Astra selection with default effort", async ({page}) => {
  const gate = Promise.withResolvers<void>();
  const received = Promise.withResolvers<void>();
  const requests: unknown[] = [];
  await page.addInitScript(() => localStorage.setItem("exui-solo-model-v1:home", JSON.stringify({ model: "gpt-6.3-astra", effort: "ultra" })));
  await page.route("**/api/control/models*", async (route) => {
    received.resolve();
    await gate.promise;
    await route.continue();
  });
  await page.route("**/api/sessions", async (route) => {
    if (route.request().method() !== "POST") return route.continue();
    requests.push(route.request().postDataJSON());
    await route.fulfill({ status:409, json:{error:{code:"fixture",message:"launch held"}} });
  });
  const box = page.getByRole("textbox", { name: "Message Codex" });
  try {
    const catalog = page.waitForResponse((r) => r.url().endsWith("/api/control/agent-team"));
    await page.goto("/?cwd=" + encodeURIComponent(newProject()));
    await Promise.all([received.promise, catalog]);
    await box.fill("Test waiting for model discovery");
    await page.getByRole("button", { name: "Send message" }).click();
    await expect(page.getByText(/saved model or effort isn't available yet/)).toBeVisible();
    await expect(box).toHaveValue("Test waiting for model discovery");
    expect(requests).toHaveLength(0);
  } finally {
    gate.resolve();
  }
  await expect(page.getByRole("button", {name:"Reasoning effort: ultra"})).toBeVisible();
  await page.getByRole("button", {name:"Send message"}).click();
  await page.getByRole("button", {name:"Trust and start"}).click();
  await expect.poll(() => requests).toMatchObject([{options:{model:astra,effort:"ultra"}}]);
});

test("effort picked on an inherited Astra model survives another reload before sending", async ({ page }) => {
  await startSession(page, "keep the inherited effort");
  await expect(page.getByText("You said:")).toBeVisible();
  await expect(page.getByRole("button", { name: "Send message" })).toBeVisible();
  const id = new URL(page.url()).searchParams.get("id")!;
  const session = "/api/sessions/" + id;
  await stopSession(page, id);
  await expect.poll(async () => (await (await page.request.get(session)).json()).snapshot).toBeNull();
  // A native chat created outside this browser has no saved ExUI picker choice.
  await page.route("**" + session + "/messages**", async (route) => {
    if (route.request().method() !== "GET") return route.continue();
    const response = await route.fetch();
    await route.fulfill({ response, json: { ...await response.json(), model: astra, effort: "xhigh" } });
  });
  await page.reload();
  const model = page.getByRole("button", { name: /^Model: / });
  const effort = page.getByRole("button", { name: /^Reasoning effort:/ });
  await expect(model).toContainText(astra);
  await expect(effort).toHaveAccessibleName("Reasoning effort: xhigh");
  expect(await page.evaluate((id) => localStorage.getItem("exui-solo-model-v1:" + id), id)).toBeNull();
  for (const choice of ["Ultra", "Default", "Ultra"]) {
    await effort.click();
    await page.getByRole("menuitem", { name: choice, exact: true }).click();
    const label = "Reasoning effort: " + choice.toLowerCase();
    await expect(effort).toHaveAccessibleName(label);
    await page.reload();
    await expect(model).toContainText(astra);
    await expect(effort).toHaveAccessibleName(label);
  }
  const sent: unknown[] = [];
  await page.route("**" + session + "/messages", async (route) => {
    if (route.request().method() !== "POST") return route.fallback();
    sent.push(route.request().postDataJSON());
    await route.fulfill({ status: 409, json: { error: { code: "fixture", message: "Launch held" } } });
  });
  await page.getByRole("textbox", { name: "Message Codex" }).fill("Resume after reload");
  await page.getByRole("button", { name: "Send message" }).click();
  await expect.poll(() => sent).toMatchObject([{ options: { model: astra, effort: "ultra" } }]);
  expect(await page.evaluate(() => localStorage.getItem("exui-solo-model-v1:home"))).toBeNull();
});

test("a pending model change keeps the next draft editable and cannot send using the old provider", async ({ page }) => {
  const check = watchConsole(page);
  await startSession(page, "Starting a session for switching models");
  await expect(page.getByRole("button", { name: "Copy code" })).toBeVisible();
  const id = new URL(page.url()).searchParams.get("id")!;
  const neon = "gemini-4-neon-xhigh";
  await page.evaluate(({ id, neon }) => localStorage.setItem("exui-solo-model-v1:" + id, neon), { id, neon });
  await page.route("**/api/control/agent-team", async (route) => {
    const response = await route.fetch();
    const data = await response.json();
    data.google = { installed: true, error: null, limits: [], claudeLimits: [], models: [{ displayName: "Neon XHigh", value: neon }] };
    await route.fulfill({ response, json: data });
  });
  await page.reload();
  const model = page.getByRole("button", { name: /^Model: / });
  await expect(model).toContainText(/Neon/i);
  const release = Promise.withResolvers<void>();
  const messages: string[] = [];
  await page.route("**/api/sessions/*/control", async (route) => {
    if (route.request().postDataJSON().subtype === "set_model") await release.promise;
    await route.continue();
  });
  page.on("request", (request) => {
    if (request.method() === "POST" && new URL(request.url()).pathname === `/api/sessions/${id}/messages`) messages.push(request.postData()!);
  });
  const box = page.getByRole("textbox", { name: "Message Codex" });
  const send = page.getByRole("button", { name: "Send message" });
  const text = "Send only after confirmation";
  try {
    await model.click();
    await page.getByRole("menuitem", { name: sol }).click();
    await expect(page.getByText("Applying your settings…")).toBeVisible();
    await box.fill(text);
    await box.press("Enter");
    await expect(box).toHaveValue(text);
    await expect(send).toBeDisabled();
    expect(messages).toHaveLength(0);
  } finally {
    release.resolve();
  }
  await expect(model).toContainText(sol);
  await expect(send).toBeEnabled();
  await expect(box).toHaveValue(text);
  await send.click();
  await expect(page.getByRole("button", { name: "Copy code" })).toHaveCount(2);
  expect(messages).toHaveLength(1);
  expect(messages[0]).not.toContain(neon);
  check();
});
