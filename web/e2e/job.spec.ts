import { expect } from "@playwright/test";
import { signedInTest as test } from "./helpers";

test("one Cancel waits for the job, reports a refusal and recovers a missed event by polling", async ({ page }) => {
  let cancelCount = 0;
  let started = false;
  let finished = false;
  let runningPolls = 0;
  const job = { id: "fixture-plugin", kind: "plugin-install", title: "Installing a test plugin", status: "running", log: [], result: null, error: null, startedAt: Date.now(), finishedAt: null };
  const start = Promise.withResolvers<void>();
  const release = Promise.withResolvers<void>();
  await page.route("**/api/control/plugins/install", async (route) => {
    start.resolve();
    await release.promise;
    started = true;
    await route.fulfill({ json: { job } });
  });
  await page.route("**/api/control/jobs", (route) => {
    if (started && !finished) runningPolls++;
    return route.fulfill({ json: { jobs: !started ? [] : finished ? [{ ...job, status: "cancelled", finishedAt: Date.now() }] : [job] } });
  });
  await page.route("**/api/control/jobs/fixture-plugin/cancel", (route) => {
    expect(route.request().method()).toBe("POST");
    cancelCount++;
    if (cancelCount === 1) return route.fulfill({ status: 503, json: { error: { message: "Fixture rejection" } } });
    return route.fulfill({ status: 204 });
  });
  await page.goto("/control?section=plugins&tab=browse");
  await page.getByRole("button", { name: "Install", exact: true }).first().click();
  const dialog = page.getByRole("dialog", { name: /^Install / });
  const button = (name: string) => dialog.getByRole("button", { name, exact: true });
  await button("Install").click();
  try {
    await start.promise;
    await expect(button("Cancel")).toHaveCount(0);
    await expect(button("Run in background")).toHaveCount(0);
    await page.keyboard.press("Escape");
    await expect(dialog).toBeVisible();
  } finally { release.resolve(); }
  await expect(button("Run in background")).toBeVisible();
  await expect(button("Cancel")).toBeVisible();
  await expect(button("Cancel")).toHaveCount(1);
  await button("Cancel").click();
  await expect(dialog.getByRole("alert")).toContainText("Fixture rejection");
  expect(cancelCount).toBe(1);
  const polls = runningPolls;
  await button("Cancel").click();
  await expect(button("Cancelling…")).toBeDisabled();
  await expect.poll(() => runningPolls).toBeGreaterThan(polls);
  await expect(button("Done")).toHaveCount(0);
  await expect(dialog.getByRole("alert")).toHaveCount(0);
  finished = true;
  await expect(dialog.getByText(/— cancelled/)).toBeVisible({ timeout: 8_000 });
  await button("Done").click();
  await expect(dialog).toHaveCount(0);
  expect(cancelCount).toBe(2);
});

for (const dropResponse of [true, false]) {
  test(`plugin install with a ${dropResponse ? "lost" : "delayed"} response can be tracked in the background`, async ({ page }) => {
    const reply = Promise.withResolvers<void>();
    const plugin = { pluginId: "fixture@catalog", name: "Test Plugin", version: "1" };
    let job: Record<string, unknown> | undefined;
    let installed = false;
    let posts = 0;
    await page.route("**/api/control/plugins?available=true", (route) => route.fulfill({
      json: { available: [plugin], installed: installed ? [{ id: plugin.pluginId }] : [] },
    }));
    await page.route("**/api/control/plugins/install", async (route) => {
      posts++;
      const { requestId } = route.request().postDataJSON();
      expect(requestId).toBeTruthy();
      job = { id: "tracked", pluginId: plugin.pluginId, requestId, kind: "plugin-install", title: "Installing Test Plugin", status: "running", log: [], startedAt: Date.now(), finishedAt: null };
      if (dropResponse) await route.abort();
      else {
        await reply.promise;
        await route.fulfill({ json: { job } });
      }
    });
    await page.route("**/api/control/jobs", (route) => route.fulfill({
      json: { jobs: job ? [installed ? { ...job, status: "succeeded", finishedAt: Date.now() } : job] : [] },
    }));
    await page.goto("/control?section=plugins&tab=browse");
    const install = page.getByRole("button", { name: "Install", exact: true });
    await install.click();
    const dialog = page.getByRole("dialog", { name: "Install Test Plugin" });
    await dialog.getByRole("button", { name: "Install", exact: true }).click();
    try {
      await expect(dialog.getByText("Installing Test Plugin", { exact: true })).toBeVisible();
      await expect(dialog.getByRole("button", { name: "Cancel" })).toHaveCount(1);
      await expect(dialog.getByRole("button", { name: "Install", exact: true })).toHaveCount(0);
      await dialog.getByRole("button", { name: "Run in background" }).click();
      const progress = page.getByRole("button", { name: "Show progress" });
      await progress.click();
      await expect(dialog.getByRole("button", { name: "Cancel" })).toHaveCount(1);
      await dialog.getByRole("button", { name: "Run in background" }).click();
      installed = true;
      await expect(progress).toHaveCount(0);
      await expect(page.getByText("Installed", { exact: true })).toHaveCount(2);
    } finally { reply.resolve(); }
    await expect(install).toHaveCount(0);
    expect(posts).toBe(1);
  });
}

for (const reopen of [true, false]) {
  test(`a ${reopen ? "reopened" : "lost-reply"} install stays attached to its own cancellation during a retry`, async ({ page }) => {
    const plugin = { pluginId: "tool@catalog", name: "Pinned Plugin" };
    const first = { id: "operation-a", kind: "plugin-install", pluginId: plugin.pluginId, title: "First operation",
      status: "running", requestId: "", startedAt: 1, finishedAt: null, log: [] };
    const second = { ...first, id: "operation-b", requestId: "other-tab", title: "New retry", startedAt: 3 };
    let accepted = false;
    let cancelled = false;
    let retried = false;
    const cancelledIds: string[] = [];
    await page.route("**/api/control/plugins?available=true", (route) =>
      route.fulfill({ json: { available: [plugin], installed: [] } }));
    await page.route("**/api/control/plugins/install", (route) => {
      first.requestId = route.request().postDataJSON().requestId;
      accepted = true;
      return reopen ? route.fulfill({ json: { job: first } }) : route.abort();
    });
    await page.route("**/api/control/jobs", (route) => {
      if (cancelled) retried = true;
      const jobs = cancelled ? [second, { ...first, status: "cancelled", finishedAt: 2 }] : accepted ? [first] : [];
      return route.fulfill({ json: { jobs } });
    });
    await page.route("**/api/control/jobs/*/cancel", (route) => {
      cancelledIds.push(new URL(route.request().url()).pathname.split("/").at(-2)!);
      cancelled = true;
      return route.fulfill({ status: 204 });
    });
    await page.goto("/control?section=plugins&tab=browse");
    const dialog = page.getByRole("dialog", { name: "Install Pinned Plugin" });
    const action = (name: string) => dialog.getByRole("button", { name, exact: true });
    await page.getByRole("button", { name: "Install", exact: true }).click();
    await action("Install").click();
    await expect(dialog.getByText("First operation")).toBeVisible();
    if (reopen) {
      await action("Run in background").click();
      await page.getByRole("button", { name: "Show progress" }).click();
    }
    await action("Cancel").click();
    await expect.poll(() => retried).toBe(true);
    await expect(dialog.getByText(/First operation — cancelled/)).toBeVisible();
    await expect(dialog.getByText("New retry")).toHaveCount(0);
    await expect(action("Cancel")).toHaveCount(0);
    await action("Done").click();
    await page.getByRole("button", { name: "Show progress" }).click();
    await expect(dialog.getByText("New retry")).toBeVisible();
    expect(cancelledIds).toEqual(["operation-a"]);
  });
}
