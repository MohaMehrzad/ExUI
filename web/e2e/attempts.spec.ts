import { execFileSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, realpathSync, renameSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect } from "@playwright/test";
import { openHome, signedInTest as test, watchConsole } from "./helpers";

// "Try N ways": one prompt, several sessions in their own copies of a repository; keep one.

function makeRepo(name = "repo"): string {
  const dir = mkdtempSync(join(process.env.EXUI_E2E_DIR!, name + "-"));
  const git = (...args: string[]) => execFileSync("/usr/bin/git", ["-C", dir, ...args], {
    env: { HOME: process.env.EXUI_E2E_DIR!, PATH: "/usr/bin:/bin", GIT_CONFIG_NOSYSTEM: "1", GIT_CONFIG_GLOBAL: "/dev/null" },
  });
  git("init", "-q");
  writeFileSync(join(dir, "README.md"), "hello\n");
  git("add", "--", "README.md");
  git("-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "init");
  return realpathSync(dir);
}

test.describe("try several ways", () => {
  test("two attempts side by side; keeping one puts its change in the working tree", async ({ page }) => {
    const check = watchConsole(page);
    const repo = makeRepo();
    await openHome(page);
    await page.goto(`/?cwd=${encodeURIComponent(repo)}`);
    await page.getByRole("button", { name: /Try one way/ }).click();
    await page.getByRole("menuitem", { name: "2 ways, side by side" }).click();
    await page.getByRole("textbox", { name: "Message Codex" }).fill("please write it");
    await page.getByRole("button", { name: "Send message" }).click();
    await page.getByRole("button", { name: "Trust and start" }).click();
    await expect(page).toHaveURL(/\/attempts\?id=/);

    const second = page.getByRole("region", { name: /Attempt 2/ });
    await expect(page.getByRole("region", { name: /Attempt 1/ }).getByText("fake-output.txt")).toBeVisible({ timeout: 15_000 });
    await expect(second.getByText("fake-output.txt")).toBeVisible({ timeout: 15_000 });
    await second.getByRole("button", { name: "Show the diff" }).click();
    await expect(second.getByText(/Prefer the smallest change/).first()).toBeVisible();

    await expect(second.getByRole("button", { name: "Keep this one" })).toBeEnabled({ timeout: 15_000 });
    await second.getByRole("button", { name: "Keep this one" }).click();
    await page.getByRole("alertdialog").getByRole("button", { name: "Keep this one" }).click();
    await expect(page.getByText(/You kept attempt 2/)).toBeVisible();
    expect(readFileSync(join(repo, "fake-output.txt"), "utf8")).toContain("Prefer the smallest change");
    check();
  });

  test("refreshes a same-size edit and rejects a change made during confirmation", async ({ page }) => {
    const repo = makeRepo("preview");
    await page.goto(`/?cwd=${encodeURIComponent(repo)}`);
    await page.getByRole("button", { name: /Try one way/ }).click();
    await page.getByRole("menuitem", { name: "2 ways, side by side" }).click();
    await page.getByRole("textbox", { name: "Message Codex" }).fill("please write it");
    const created = page.waitForResponse((r) => r.request().method() === "POST" && new URL(r.url()).pathname === "/api/attempts" && r.ok());
    await page.getByRole("button", { name: "Send message" }).click();
    await page.getByRole("button", { name: "Trust and start" }).click();
    const group = await (await created).json();
    const first = page.getByRole("region", { name: /Attempt 1/ });
    const keep = first.getByRole("button", { name: "Keep this one" });
    await expect(keep).toBeEnabled({ timeout: 15_000 });
    const copy = realpathSync(group.attempts[0].worktree);
    expect(copy.startsWith(join(process.env.EXUI_E2E_DIR!, "data", "worktrees") + "/")).toBe(true);
    const file = join(copy, "fake-output.txt");
    writeFileSync(file, "reviewOne\n");
    await first.getByRole("button", { name: "Show the diff" }).click();
    await expect(first.getByText(/reviewOne/).first()).toBeVisible();
    writeFileSync(file, "reviewTwo\n");
    await expect(first.getByText(/reviewTwo/).first()).toBeVisible();
    await keep.click();
    writeFileSync(file, "lastValue\n");
    const rejected = page.waitForResponse((r) => r.url().endsWith("/1/keep"));
    await page.getByRole("alertdialog").getByRole("button", { name: "Keep this one" }).click();
    expect((await rejected).status()).toBe(409);
    expect(readFileSync(file, "utf8")).toBe("lastValue\n");
    expect(existsSync(join(repo, "fake-output.txt"))).toBe(false);
    await expect(first.getByText(/lastValue/).first()).toBeVisible();
    await keep.click();
    await page.getByRole("alertdialog").getByRole("button", { name: "Keep this one" }).click();
    await expect(page.getByText(/You kept attempt 1/)).toBeVisible();
    expect(readFileSync(join(repo, "fake-output.txt"), "utf8")).toBe("lastValue\n");
  });

  test("cleanup retry leaves a later working tree edit intact", async ({ page }) => {
    const repo = makeRepo("retry-repo");
    await page.goto(`/?cwd=${encodeURIComponent(repo)}`);
    await page.getByRole("button", { name: /Try one way/ }).click();
    await page.getByRole("menuitem", { name: "2 ways, side by side" }).click();
    await page.getByRole("textbox", { name: "Message Codex" }).fill("please write it");
    const created = page.waitForResponse((r) => r.request().method() === "POST" && new URL(r.url()).pathname === "/api/attempts" && r.ok());
    await page.getByRole("button", { name: "Send message" }).click();
    await page.getByRole("button", { name: "Trust and start" }).click();
    const { id } = (await (await created).json()) as { id: string };
    expect(id).toMatch(/^[a-f0-9-]+$/);
    const sandbox = process.env.EXUI_E2E_DIR!;
    const sentinel = join(sandbox, "data", "worktrees", id, "unrelated.txt");
    writeFileSync(sentinel, "preserve me");

    const keep = page.getByRole("region", { name: /Attempt 2/ }).getByRole("button", { name: "Keep this one" });
    await expect(keep).toBeEnabled({ timeout: 15_000 });
    await keep.click();
    await page.getByRole("alertdialog").getByRole("button", { name: "Keep this one" }).click();
    const retry = page.getByRole("button", { name: "Retry cleanup" });
    await expect(retry).toBeVisible();
    await expect(page.getByRole("button", { name: "Keep this one" })).toHaveCount(0);
    expect(readFileSync(sentinel, "utf8")).toBe("preserve me");
    expect(readFileSync(join(repo, "fake-output.txt"), "utf8")).toContain("Prefer the smallest change");
    renameSync(sentinel, join(repo, "saved.txt"));
    writeFileSync(join(repo, "fake-output.txt"), "later edit");
    await retry.click();
    await expect(page.getByText(/You kept attempt 2/)).toBeVisible();
    expect(readFileSync(join(repo, "fake-output.txt"), "utf8")).toBe("later edit");
  });
});
