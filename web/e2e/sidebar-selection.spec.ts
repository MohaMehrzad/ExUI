import { expect, type WebSocketRoute } from "@playwright/test";
import { openHome, signedInTest as test, startSession, stopSession } from "./helpers";

test("select across folders, cancel safely and retry only the failed deletion", async ({ page }) => {
  const defaults = { live: null, external: false, pinned: false, archived: false, updatedAt: new Date().toISOString() };
  let rows = [
    { ...defaults, sessionId: "draft", cwd: "/demo/Design", title: "Original draft" },
    { ...defaults, sessionId: "keep", cwd: "/demo/Design", title: "Approved draft" },
    { ...defaults, sessionId: "notes", cwd: "/demo/Research", title: "Interview notes" },
    { ...defaults, sessionId: "active", cwd: "/demo/Research", title: "Running analysis", external: true },
  ];
  const deleted: string[] = [];
  await page.route("**/api/sessions**", async (route, request) => {
    const path = new URL(request.url()).pathname;
    if (request.method() === "GET" && path === "/api/sessions") return route.fulfill({ json: rows });
    if (request.method() !== "DELETE") return route.fulfill({ status: 405 });
    const id = path.slice("/api/sessions/".length);
    const firstAttempt = !deleted.includes(id);
    deleted.push(id);
    if (id === "notes" && firstAttempt) {
      return route.fulfill({ status: 500, json: { error: { code: "internal", message: "Trash unavailable" } } });
    }
    rows = rows.filter((row) => row.sessionId !== id);
    return route.fulfill({ status: 204 });
  });
  await openHome(page);
  const home = page.url();
  const nav = page.getByRole("navigation", { name: "Sessions" });
  const select = nav.getByRole("button", { name: /^Select( sessions)?$/i });
  const remove = nav.getByRole("button", { name: /^Delete/ });
  const draft = nav.getByRole("checkbox", { name: /Original draft/ });
  const notes = nav.getByRole("checkbox", { name: /Interview notes/ });
  const dialog = page.getByRole("dialog", { name: /^Delete/ });
  const confirm = dialog.getByRole("button", { name: "Move to Trash" });
  await expect(nav.getByRole("button", { name: /Original draft/ })).toBeVisible();
  if (process.env.EXUI_SHOTS_DIR) await page.screenshot({ path: process.env.EXUI_SHOTS_DIR + "/sidebar-default.png" });
  await select.click();
  await expect(remove).toBeDisabled();
  await expect(nav.getByRole("checkbox", { name: /Running analysis/ })).toBeDisabled();
  await draft.click();
  await nav.getByRole("button", { name: "Cancel" }).click();
  await select.click();
  await expect(draft).not.toBeChecked();
  await draft.press("Space");
  await notes.click();
  await expect(draft).toBeChecked();
  await expect(notes).toBeChecked();
  await expect(page).toHaveURL(home);
  if (process.env.EXUI_SHOTS_DIR) await page.screenshot({ path: process.env.EXUI_SHOTS_DIR + "/sidebar-selected.png", animations: "disabled" });
  await remove.click();
  await expect(dialog).toContainText("Original draft");
  await expect(dialog).toContainText("Interview notes");
  await expect(dialog).not.toContainText("Approved draft");
  if (process.env.EXUI_SHOTS_DIR) await page.screenshot({ path: process.env.EXUI_SHOTS_DIR + "/sidebar-confirm.png", animations: "disabled" });
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(draft).toBeChecked();
  await expect(notes).toBeChecked();
  expect(deleted).toEqual([]);
  await remove.click();
  await confirm.click();
  await expect(dialog).toBeHidden();
  await expect(draft).toHaveCount(0);
  await expect(notes).toBeChecked();
  expect([...deleted].sort()).toEqual(["draft", "notes"]);
  await remove.click();
  await confirm.click();
  await expect(select).toBeVisible();
  await expect(nav).not.toContainText("Interview notes");
  await expect(nav).not.toContainText("Original draft");
  await expect(nav.getByRole("button", { name: /Approved draft/ })).toBeVisible();
  await expect(nav).toContainText("Running analysis");
  expect(deleted.slice(2)).toEqual(["notes"]);
  await expect(page).toHaveURL(home);
});

test("devices without discard permission keep search and cannot enter selection", async ({ page }) => {
  await page.route("**/api/auth/me", async (route) => {
    const response = await route.fetch();
    const me = await response.json();
    await route.fulfill({ response, json: { ...me, can: me.can.filter((cap: string) => cap !== "discard") } });
  });
  await openHome(page);
  const nav = page.getByRole("navigation", { name: "Sessions" });
  await expect(nav.getByRole("button", { name: /Search/ })).toBeEnabled();
  await expect(nav.getByRole("button", { name: "Select sessions" })).toHaveCount(0);
});

test("protects terminals and withdraws confirmation if a selected session goes live", async ({ page }) => {
  const session = { sessionId: "stopped", title: "Stopped session", cwd: "/demo", live: null, external: false };
  const rows = [session, { ...session, sessionId: "pty", title: "Hidden terminal" }];
  let stream!: WebSocketRoute;
  await page.routeWebSocket("**/api/ws", (socket) => { stream = socket; });
  await page.route("**/api/terminals", (route) => route.fulfill({ json: [{ kind: "codex", session_id: "pty", exitCode: null }] }));
  let requests = 0;
  await page.route("**/api/sessions**", (route) => {
    if (route.request().method() === "DELETE") requests++;
    return route.fulfill({ json: rows });
  });
  await openHome(page);
  const nav = page.getByRole("navigation", { name: "Sessions" });
  const select = nav.getByRole("button", { name: "Select sessions" });
  await select.click();
  await expect(nav.getByRole("checkbox", { name: /Hidden terminal/ })).toBeDisabled();
  const row = nav.getByRole("checkbox", { name: /Stopped session/ });
  await row.click();
  await nav.getByRole("button", { name: "Delete" }).click();
  const dialog = page.getByRole("dialog", { name: /^Delete/ });
  await expect(dialog).toBeVisible();
  await expect.poll(() => !!stream).toBe(true);
  stream.send(JSON.stringify({ type: "live", status: { ...session, state: "running", pending: 0, kind: "chat" } }));
  await expect(dialog.getByRole("button", { name: "Move to Trash" })).toBeDisabled();
  await page.keyboard.press("Escape");
  await expect(row).toBeDisabled();
  await expect(row).not.toBeChecked();
  await expect(nav.getByRole("button", { name: "Cancel" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(select).toBeFocused();
  expect(requests).toBe(0);
});

test("a stopped conversation can be selected and successful removal returns home", async ({ page }) => {
  const prompt = "A conversation for sidebar testing";
  await startSession(page, prompt);
  await expect(page.getByText("You said:")).toBeVisible();
  const id = new URL(page.url()).searchParams.get("id")!;
  const nav = page.getByRole("navigation", { name: "Sessions" });
  await nav.getByRole("button", { name: "Select sessions" }).click();
  const row = nav.getByRole("checkbox", { name: new RegExp(prompt) });
  await expect(row).toBeDisabled();
  await stopSession(page, id);
  await expect(row).toBeEnabled();
  // Keep even the disposable transcript out of the Mac's real Trash in the routine test suite.
  let deleted = false;
  await page.route("**/api/sessions**", async (route, req) => {
    if (req.method() === "DELETE") {
      expect(new URL(req.url()).pathname).toBe(`/api/sessions/${id}`);
      deleted = true;
      return route.fulfill({ status: 204 });
    }
    if (deleted && new URL(req.url()).pathname === "/api/sessions") return route.fulfill({ json: [] });
    return route.continue();
  });
  await row.click();
  await nav.getByRole("button", { name: "Delete" }).click();
  await page.getByRole("button", { name: "Move to Trash" }).click();
  await expect(page).toHaveURL(/\/$/);
  expect(deleted).toBe(true);
  await expect(nav).not.toContainText(prompt);
});
