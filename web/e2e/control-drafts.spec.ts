import { expect, type Page } from "@playwright/test";
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { project, signedInTest as test } from "./helpers";

async function workspace(page: Page, config = "") {
  const path = mkdtempSync(join(dirname(project()), "settings-fixture-"));
  mkdirSync(join(path, ".codex"));
  const file = join(path, ".codex", "config.toml");
  writeFileSync(file, config);
  await page.goto("/");
  await page.evaluate(async (path) => {
    const csrf = document.cookie.match(/exui_csrf=([^;]+)/)?.[1] ?? "";
    for (const method of ["POST", "PATCH"]) {
      const result = await fetch("/api/workspaces", {
        method, headers: { "content-type": "application/json", "x-exui-csrf": csrf },
        body: JSON.stringify(method === "POST" ? { path } : { path, trusted: true }),
      });
      if (!result.ok) throw new Error("Fixture workspace setup failed " + result.status);
    }
  }, path);
  return { path, file, read: () => readFileSync(file, "utf8"),
    at: (section: string) => "/control?" + new URLSearchParams({ section, project: path }).toString() };
}

const initial = '[shell_environment_policy.set]\nFIRST = "original value"\n';
const field = (page: Page, name: string) => page.getByRole("textbox", { name, exact: true }).first();
const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true }).first();

test("a masked rename retains its value and a conflicting save never retries stale rows", async ({ page }) => {
  const w = await workspace(page, initial);
  await page.goto(w.at("advanced"));
  const key = field(page, "Name");
  await expect(key).toHaveValue("FIRST");
  await key.fill("RENAMED");
  const value = field(page, "Value of RENAMED");
  await expect(value).toHaveValue("");
  await expect(value).toHaveAttribute("placeholder", /unchanged/);
  const save = button(page, "Save variables");
  await save.click();
  await expect(save).toHaveCount(0);
  expect(w.read()).toContain('RENAMED = "original value"');
  await value.fill("my edit");
  const statuses: number[] = [];
  await page.route("**/api/control/settings/project*", async (route) => {
    if (route.request().method() !== "PATCH") return route.continue();
    if (!statuses.length) writeFileSync(w.file, w.read() + 'SECOND = "concurrent"\n');
    const response = await route.fetch();
    statuses.push(response.status());
    await route.fulfill({ response });
  });
  await save.click();
  const merge = button(page, "Merge latest variables");
  await expect(merge).toBeVisible();
  await expect(value).toHaveValue("my edit");
  await expect(save).toBeDisabled();
  expect(statuses).toEqual([409]);
  expect(w.read()).toContain('SECOND = "concurrent"');
  await merge.click();
  await expect(field(page, "Value of SECOND")).toHaveAttribute("placeholder", /unchanged/);
  await save.click();
  await expect(save).toHaveCount(0);
  expect(statuses).toEqual([409, 200]);
  expect(w.read()).toContain('RENAMED = "my edit"');
  expect(w.read()).toContain('SECOND = "concurrent"');
});

test("identical environment scopes retain independent drafts", async ({ page }) => {
  const w = await workspace(page);
  await page.goto(w.at("advanced"));
  await button(page, "Add variable").click();
  await field(page, "Name").fill("PROJECT_ONLY");
  await field(page, "Value of PROJECT_ONLY").fill("private draft");
  const target = page.getByRole("radiogroup", { name: "Save changes for" });
  await target.getByRole("radio", { name: "All projects" }).click();
  await expect(field(page, "Value of PROJECT_ONLY")).toHaveCount(0);
  await expect(button(page, "Save variables")).toHaveCount(0);
  await target.getByRole("radio", { name: "This project" }).click();
  await expect(field(page, "Value of PROJECT_ONLY")).toHaveValue("private draft");
  await button(page, "Save variables").click();
  await expect(button(page, "Save variables")).toHaveCount(0);
  expect(w.read()).toContain('PROJECT_ONLY = "private draft"');
});

test("switching projects removes the selected item and a stale deep link cannot edit it", async ({ page }) => {
  const a = await workspace(page);
  const b = await workspace(page);
  const left = join(a.path, "AGENTS.md");
  const right = join(b.path, "AGENTS.md");
  writeFileSync(left, "instructions A");
  writeFileSync(right, "instructions B");
  await page.goto(a.at("memory"));
  await page.getByText(left, { exact: true }).first().click();
  const editor = page.locator(".cm-content").first();
  await expect(editor).toHaveText("instructions A");
  const scope = page.locator("#cc-scope");
  await scope.selectOption(b.path);
  await page.waitForURL((u) => u.searchParams.get("project") === b.path && !u.searchParams.has("item"));
  await expect(editor).toHaveCount(0);
  await page.getByText(right, { exact: true }).first().click();
  await expect(editor).toHaveText("instructions B");
  await editor.click();
  await page.keyboard.press("ControlOrMeta+a");
  await page.keyboard.insertText("edited B");
  await button(page, "Save").click();
  await expect(page.getByText("Saved", { exact: true })).toBeVisible();
  expect(readFileSync(left, "utf8")).toBe("instructions A");
  expect(readFileSync(right, "utf8")).toBe("edited B");
  await page.goto(b.at("memory") + "&item=" + encodeURIComponent(left));
  await expect(page.getByText(/isn't available under the selected project/)).toBeVisible();
  await expect(editor).toHaveCount(0);
  await expect(button(page, "Save")).toHaveCount(0);
  await expect(button(page, "Delete")).toHaveCount(0);
});

for (const kind of ["agents", "advanced"] as const) {
  test(`${kind} keeps later typing across a save, section navigation, and a second save`, async ({ page }) => {
    const w = await workspace(page, 'model = "base"\n');
    const agent = kind === "agents";
    let path = w.file;
    await page.goto(w.at(kind));
    if (agent) {
      await button(page, "New agent").click();
      const dialog = page.getByRole("dialog", { name: "New agent" });
      await dialog.getByLabel("Name").fill("fixture");
      await dialog.getByLabel("What is it for?").fill("Test only");
      await dialog.getByRole("button", { name: "Create" }).click();
      path = join(w.path, ".codex", "agents", "fixture.toml");
    }
    const area = agent ? page.getByLabel("Model", { exact: true }) : page.locator(".cm-content").first();
    const type = async (value: string) => {
      if (agent) return area.fill(value);
      await area.click();
      await page.keyboard.press("ControlOrMeta+a");
      await page.keyboard.insertText('model = "' + value + '"');
    };
    const check = (value: string) => agent ? expect(area).toHaveValue(value) : expect(area).toContainText(value);
    const save = button(page, agent ? "Save" : "Save file");
    await type("submitted-v1");
    await expect(page.getByRole("button", { name: agent ? "Save" : "Save file", exact: true })).toHaveCount(1);
    const url = page.url();
    const first = Promise.withResolvers<number>();
    const gate = Promise.withResolvers<void>();
    const revision: string[] = [];
    await page.route(agent ? "**/api/control/resources/item" : "**/api/control/settings/project*", async (route) => {
      if (route.request().method() !== "PUT") return route.continue();
      revision.push(route.request().postDataJSON().baseHash);
      const response = await route.fetch();
      first.resolve(response.status());
      await gate.promise;
      await route.fulfill({ response });
    });
    await save.click();
    try {
      expect(await first.promise).toBe(200);
      await type("newer-draft");
      await check("newer-draft");
    } finally {
      gate.resolve();
    }
    await expect(save).toBeEnabled();
    expect(readFileSync(path, "utf8")).toContain("submitted-v1");
    await check("newer-draft");
    await page.getByRole("link", { name: "Permissions", exact: true }).first().click();
    await expect(page.getByRole("heading", { name: "Permissions", exact: true })).toBeVisible();
    await page.goBack();
    await expect(page).toHaveURL(url);
    await check("newer-draft");
    await save.click();
    await expect(save).toBeDisabled();
    await expect.poll(() => readFileSync(path, "utf8")).toContain("newer-draft");
    expect(revision).toHaveLength(2);
    expect(revision[0]).not.toBe(revision[1]);
  });
}

test("typing a masked value through the original prefix keeps every character", async ({ page }) => {
  const w = await workspace(page, '[shell_environment_policy.set]\nFIRST = "1"\n');
  await page.goto(w.at("advanced"));
  const value = field(page, "Value of FIRST");
  await value.pressSequentially("10");
  await expect(value).toHaveValue("10");
  await button(page, "Save variables").click();
  await expect(button(page, "Save variables")).toHaveCount(0);
  expect(w.read()).toContain('FIRST = "10"');
});

test("editing another setting leaves a path to save developer instructions", async ({ page }) => {
  const w = await workspace(page, 'developer_instructions = "old"\n');
  await page.goto(w.at("models"));
  const text = field(page, "Developer instructions");
  await expect(text).toHaveValue("old");
  await text.fill("update me");
  await page.getByRole("combobox", { name: "Answer length" }).selectOption("low");
  await button(page, "Keep both changes").click();
  await button(page, "Save instructions").click();
  await expect(button(page, "Save instructions")).toHaveCount(0);
  expect(w.read()).toContain('model_verbosity = "low"');
  expect(w.read()).toContain('developer_instructions = "update me"');
});

test("a Delete confirmation uses the hash from when it opened", async ({ page }) => {
  const w = await workspace(page);
  const file = join(w.path, "AGENTS.md");
  writeFileSync(file, "my original instructions");
  await page.goto(w.at("memory") + "&item=" + encodeURIComponent(file));
  await expect(page.locator(".cm-content").first()).toHaveText("my original instructions");
  await button(page, "Delete").click();
  const dialog = page.getByRole("alertdialog");
  await expect(dialog).toBeVisible();
  const original = await page.evaluate(async ({ path, project }) => {
    const csrf = document.cookie.match(/exui_csrf=([^;]+)/)?.[1] ?? "";
    const resource = "/api/control/resources/item";
    const { hash } = await (await fetch(resource + "?path=" + encodeURIComponent(path))).json();
    const response = await fetch(resource, { method: "PUT",
      headers: { "content-type": "application/json", "x-exui-csrf": csrf },
      body: JSON.stringify({ path, project, baseHash: hash, content: "edited elsewhere" }) });
    if (!response.ok) throw new Error("Second edit failed");
    return hash as string;
  }, { path: file, project: w.path });
  await expect(page.locator(".cm-content").first()).toHaveText("edited elsewhere");
  // The fixture must never invoke the system Trash on success.
  await page.route("**/api/control/resources/item?*", (route) => route.request().method() === "DELETE"
    ? route.fulfill({ status: 409, json: { error: { message: "The file changed" } } })
    : route.continue());
  const request = page.waitForRequest((r) => r.method() === "DELETE");
  await dialog.getByRole("button", { name: "Move to Trash" }).click();
  const target = new URL((await request).url());
  expect(target.searchParams.get("baseHash")).toBe(original);
  expect(target.searchParams.get("project")).toBe(w.path);
  expect(readFileSync(file, "utf8")).toBe("edited elsewhere");
});

test("a removed agent's draft can still be recovered without a writable editor", async ({ page }) => {
  const w = await workspace(page);
  const file = join(w.path, ".codex", "agents", "missing.toml");
  mkdirSync(dirname(file));
  writeFileSync(file, 'name = "missing"\ndescription = "fixture"\ndeveloper_instructions = "original"\n');
  await page.goto(w.at("agents") + "&item=" + encodeURIComponent(file));
  await page.getByLabel("Model", { exact: true }).fill("unsaved-model");
  await page.getByRole("link", { name: "Permissions", exact: true }).first().click();
  await expect(page.getByRole("heading", { name: "Permissions", exact: true })).toBeVisible();
  await page.route("**/api/control/resources?*", (route) => route.fulfill({ json: { items: [] } }));
  await page.goBack();
  // Re-entering a project must revalidate even a warm list.
  const recovery = page.getByLabel("Unsaved file");
  await expect(recovery).toHaveValue(/unsaved-model/);
  await expect(recovery).not.toBeEditable();
  await expect(button(page, "Save")).toHaveCount(0);
  await button(page, "Discard changes").click();
  await expect(recovery).toHaveCount(0);
});

const mcpFile = '[mcp_servers.echo]\ncommand = "/bin/cat"\n[mcp_servers.echo.env]\nFIRST = "one"\nSECOND = "two"\n';

async function editServer(page: Page) {
  const w = await workspace(page, mcpFile);
  await page.goto(w.at("mcp"));
  await button(page, "More for echo").click();
  await page.getByRole("menuitem", { name: /Edit/ }).click();
  const dialog = page.getByRole("dialog", { name: "Edit echo" });
  await expect(dialog).toBeVisible();
  return { w, dialog, command: dialog.getByLabel("Command", { exact: true }), save: dialog.getByRole("button", { name: "Save", exact: true }) };
}

test("MCP arguments preserve repetition, commas, spaces, empty values and a last uncommitted argument", async ({ page }) => {
  const { dialog, save } = await editServer(page);
  const argument = dialog.getByRole("textbox", { name: "Arguments" });
  const enter = async (value: string) => {
    await argument.fill(value);
    await argument.press("Enter");
  };
  for (const value of ["-e", "a,b", "-e", "last", "-e", " two words ", ""]) await enter(value);
  await dialog.getByRole("button", { name: "Remove argument 5" }).click();
  await enter("print(1)\nprint(2)");
  await argument.fill("one");
  await argument.press("Shift+Enter");
  await argument.pressSequentially("two");
  await argument.press("Enter");
  await argument.fill("pending");
  const saved = page.waitForResponse((r) => r.request().method() === "PUT" && r.url().endsWith("/mcp/echo"));
  await save.click();
  const response = await saved;
  expect(response.status()).toBe(204);
  expect(response.request().postDataJSON().config.args).toEqual(["-e", "a,b", "-e", "last", " two words ", "", "print(1)\nprint(2)", "one\ntwo", "pending"]);
  await expect(dialog).toBeHidden();
  await button(page, "More for echo").click();
  await page.getByRole("menuitem", { name: /Edit/ }).click();
  await expect(dialog.getByText('"-e"', { exact: true })).toHaveCount(2);
  await expect(dialog.getByText('"a,b"', { exact: true })).toBeVisible();
  await expect(dialog.getByText(JSON.stringify("print(1)\nprint(2)"), { exact: true })).toBeVisible();
});

test("MCP delayed reveals cannot undo row removal, and an external edit blocks the entire stale save", async ({ page }) => {
  const { w, dialog, command, save } = await editServer(page);
  const ready = Promise.withResolvers<void>();
  const gate = Promise.withResolvers<void>();
  await page.route("**/api/control/mcp/echo/secret?**", async (route) => {
    const response = await route.fetch();
    ready.resolve();
    await gate.promise;
    await route.fulfill({ response });
  });
  await dialog.getByRole("button", { name: "Show", exact: true }).first().click();
  const second = dialog.getByRole("button", { name: "Remove SECOND" });
  try {
    await ready.promise;
    await second.click();
    await expect(second).toHaveCount(0);
  } finally { gate.resolve(); }
  await expect(dialog.getByLabel("Value of FIRST")).toHaveValue("one");
  await expect(second).toHaveCount(0);
  await command.fill("/bin/echo");
  const latest = mcpFile + 'THIRD = "another value"\n';
  writeFileSync(w.file, latest);
  const response = page.waitForResponse((r) => r.request().method() === "PUT" && r.url().endsWith("/mcp/echo"));
  await save.click();
  expect((await response).status()).toBe(409);
  await expect(dialog.getByRole("alert")).toContainText("changed");
  await expect(command).toHaveValue("/bin/echo");
  expect(w.read()).toBe(latest);
});

for (const success of [true, false]) {
  test(`MCP ignores a superseded ${success ? "success" : "failure"} and accepts a new test`, async ({ page }) => {
    const { dialog, command } = await editServer(page);
    const checked = Promise.withResolvers<void>();
    const gate = Promise.withResolvers<void>();
    await page.route("**/api/control/mcp/test", async (route) => {
      const response = await route.fetch();
      checked.resolve();
      await gate.promise;
      if (success) await route.fulfill({ response });
      else await route.fulfill({ status: 503, json: { error: { message: "Superseded test" } } });
    }, { times: 1 });
    const check = dialog.getByRole("button", { name: "Test connection" });
    await check.click();
    try {
      await checked.promise;
      await command.fill("/bin/echo");
    } finally { gate.resolve(); }
    await expect(check).toBeEnabled();
    await expect(dialog.getByText(/Connected · 2 tools/)).toHaveCount(0);
    await expect(dialog.getByRole("alert")).toHaveCount(0);
    await command.fill("/bin/cat");
    await expect(dialog.getByText(/Connected · 2 tools/)).toHaveCount(0);
    await check.click();
    await expect(dialog.getByText(/Connected · 2 tools/)).toBeVisible();
  });
}

test("switching the save location edits the selected file and explains project overrides", async ({ page }) => {
  const w = await workspace(page);
  const user = {
    model: "gpt-6.2-sol", model_reasoning_effort: "high", model_verbosity: "low",
    sandbox_mode: "read-only", sandbox_workspace_write: { network_access: false }, web_search: "cached",
  };
  const projectDefaults = {
    model: "gpt-6.3-astra", model_reasoning_effort: "ultra", model_verbosity: "high",
    sandbox_mode: "workspace-write", sandbox_workspace_write: { network_access: true },
  };
  await page.route("**/api/control/settings?*", async (route) => {
    const response = await route.fetch();
    const data = await response.json();
    for (const file of data.files) {
      if (file.scope === "project") file.value = projectDefaults;
      if (file.scope === "user") file.value = user;
    }
    data.cli = { effective: { ...user, ...projectDefaults }, sources: [
      { source: "userSettings", settings: user }, { source: "projectSettings", settings: projectDefaults },
    ] };
    await route.fulfill({ response, json: data });
  });
  const editDefaults = () => page.getByRole("radiogroup", { name: "Save changes for" }).getByRole("radio", { name: "All projects" }).click();
  const model = page.getByRole("combobox", { name: "Default model" });
  const verbosity = page.getByRole("combobox", { name: "Answer length" });
  const search = page.getByRole("combobox", { name: "Web search" });
  await page.goto(w.at("models"));
  await expect(model).toHaveValue(projectDefaults.model);
  await expect(verbosity).toHaveValue("high");
  await expect(search).toHaveValue("");
  await expect(page.getByText(/currently uses Cached/)).toBeVisible();
  await editDefaults();
  await expect(model).toHaveValue(user.model);
  await expect(verbosity).toHaveValue("low");
  await expect(search).toHaveValue("cached");
  await expect(page.getByRole("radiogroup", { name: "Effort" }).getByRole("radio", { name: "High", exact: true })).toBeChecked();
  await expect(page.getByText(/currently uses Detailed/)).toBeVisible();
  await page.goto(w.at("permissions"));
  const sandbox = page.getByRole("combobox", { name: "Sandbox", exact: true });
  const network = page.getByRole("radiogroup", { name: "Network access" });
  await expect(sandbox).toHaveValue("workspace-write");
  await expect(network.getByRole("radio", { name: "On" })).toBeChecked();
  await editDefaults();
  await expect(sandbox).toHaveValue("read-only");
  await expect(network.getByRole("radio", { name: "Off" })).toBeChecked();
  await expect(page.getByText(/Network access is on for this project/)).toBeVisible();
  expect(w.read()).toBe("");
});
