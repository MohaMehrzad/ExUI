import { expect, test as base, type Page } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { realpathSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { e2eEnv } from "../playwright.config";

export const root = join(dirname(fileURLToPath(import.meta.url)), "../..");
/** The sandbox project, as the server names it (macOS's tmpdir is a symlink: /var → /private/var). */
export const project = () => realpathSync(join(process.env.EXUI_E2E_DIR!, "project"));

/** Signs this browser context in through a one-time link from the control socket. */
export async function signIn(page: Page) {
  const url = execFileSync(join(root, "target/release/exui"), ["open", "--print"], {
    env: { ...process.env, ...e2eEnv },
  })
    .toString()
    .trim()
    .replace(/^http:\/\/localhost:\d+/, "");
  await page.goto(url);
  await expect(page).toHaveURL(/\/$/);
  // The app shell has mounted (keyboard shortcuts are live).
  await expect(page.getByRole("heading", { name: "What should we work on?" })).toBeVisible();
}

/** Stops a session's Codex process, which frees one of the server's live-session slots. */
export async function stopSession(page: Page, sessionId: string) {
  await page.evaluate(async (id) => {
    const csrf = document.cookie.match(/exui_csrf=([^;]+)/)?.[1] ?? "";
    await fetch(`/api/sessions/${id}/stop`, { method: "POST", headers: { "x-exui-csrf": csrf } });
  }, sessionId);
}

/**
 * `test` with a browser context that is already signed in, once per worker. Sign-in links are rate
 * limited (`auth.exchange`, 20 a minute, crates/cui-server/src/auth.rs), so a suite with many tests
 * uses this instead of calling signIn in each one. Sessions a test starts are stopped when it ends,
 * pass or fail: the server keeps at most 8 live (DEFAULT_MAX_LIVE, crates/cui-engine/src/claude/manager.rs).
 */
export const signedInTest = base.extend<{ stopStartedSessions: void }, { workerStorageState: string }>({
  // (Playwright's `use` callback is named `provide` here so the React hooks lint rule leaves it alone.)
  storageState: ({ workerStorageState }, provide) => provide(workerStorageState),
  stopStartedSessions: [
    async ({ page }, provide) => {
      const started: Promise<string | undefined>[] = [];
      page.on("response", (r) => {
        if (r.request().method() === "POST" && new URL(r.url()).pathname === "/api/sessions" && r.ok()) {
          started.push(r.json().then((body: { sessionId?: string }) => body.sessionId, () => undefined));
        }
      });
      await provide();
      // Best effort: a cleanup problem must not fail a test that passed.
      for (const id of await Promise.all(started)) {
        if (id && !page.isClosed()) await stopSession(page, id).catch(() => {});
      }
    },
    { auto: true },
  ],
  workerStorageState: [
    async ({ browser }, provide, workerInfo) => {
      const path = join(process.env.EXUI_E2E_DIR!, `signed-in-${workerInfo.project.name}.json`);
      const page = await browser.newPage({ baseURL: workerInfo.project.use.baseURL });
      await signIn(page);
      await page.context().storageState({ path });
      await page.close();
      await provide(path);
    },
    { scope: "worker" },
  ],
});

/** Opens the home page of an already signed-in context. */
export async function openHome(page: Page) {
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "What should we work on?" })).toBeVisible();
}

/** Fails the test on any console error, uncaught exception or CSP violation. */
export function watchConsole(page: Page): () => void {
  const problems: string[] = [];
  page.on("console", (m) => {
    if (m.type() === "error") problems.push(`console: ${m.text()}`);
  });
  page.on("pageerror", (e) => problems.push(`pageerror: ${e.message}`));
  return () => expect(problems, problems.join("\n")).toEqual([]);
}

/** Starts a session in the sandbox project folder from the home page. */
export async function startSession(page: Page, prompt: string) {
  await page.goto(`/?cwd=${encodeURIComponent(project())}`);
  const box = page.getByRole("textbox", { name: "Message Codex" });
  await box.fill(prompt);
  await page.getByRole("button", { name: "Send message" }).click();
  const trust = page.getByRole("button", { name: "Trust and start" });
  // First session in the folder asks for trust.
  await Promise.race([trust.waitFor({ timeout: 5000 }).then(() => trust.click()), page.waitForURL(/\/s\?id=/, { timeout: 5000 })]).catch(() => {});
  await page.waitForURL(/\/s\?id=/);
}
