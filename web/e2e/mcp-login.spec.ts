import { expect } from "@playwright/test";
import { signedInTest as test } from "./helpers";

for (const action of ["close while starting", "close", "done", "leave page", "lost response"]) {
  test("MCP sign-in releases its own callback on " + action, async ({ page }) => {
    const opened: string[] = [];
    const handles: string[] = [];
    await page.exposeFunction("observeLink", (link: string) => { opened.push(link); });
    await page.addInitScript(() => {
      window.open = (link) => {
        void (window as unknown as { observeLink(value: string): Promise<void> }).observeLink(String(link));
        return null;
      };
    });
    const ready = Promise.withResolvers<{ loginHandle: string; authUrl: string }>();
    const resume = Promise.withResolvers<void>();
    await page.route(/\/api\/control\/mcp(?:\?.*)?$/, (route) => route.fulfill({ json: { servers: [
      { name: "pending", source: "user", scope: "user", status: "needs-auth", config: { url: "https://example.invalid/" } },
    ] } }));
    await page.route("**/api/control/mcp/pending/login", async (route) => {
      const response = await route.fetch();
      const login = await response.json();
      ready.resolve(login);
      await resume.promise;
      if (action === "lost response") await route.abort();
      else await route.fulfill({ response });
    });
    if (action !== "leave page") await page.route("**/api/control/mcp/pending/close-login", async (route) => {
      handles.push(route.request().postDataJSON().loginHandle);
      await route.continue();
    });
    await page.goto("/control?section=mcp");
    await page.getByRole("button", { name: "Sign in", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "Sign in to pending" });
    await dialog.getByRole("button", { name: "Open sign-in page" }).click();
    const { authUrl, loginHandle: handle } = await ready.promise;
    expect(handle).toBeTruthy();
    // The fake CLI uses its PID as the path in the local test response.
    expect(authUrl).toMatch(/^https:\/\/example\.invalid\/\d+$/);
    const pid = Number(new URL(authUrl).pathname.slice(1));
    const alive = () => {
      try { process.kill(pid, 0); return true; }
      catch (e) { if ((e as NodeJS.ErrnoException).code === "ESRCH") return false; throw e; }
    };
    expect(alive()).toBe(true);
    const close = dialog.getByRole("button", { name: "Close", exact: true });
    try {
      if (action === "close while starting") {
        await close.click();
        await expect(dialog).toBeHidden();
      }
    } finally { resume.resolve(); }
    if (action === "lost response") {
      await expect(dialog.getByRole("alert")).toBeVisible();
      await expect.poll(alive, { timeout: 20_000 }).toBe(false);
      expect(opened).toHaveLength(0);
      return;
    }
    if (action !== "close while starting") {
      await expect(dialog.getByRole("link", { name: "Open it again" })).toHaveAttribute("href", /^https:\/\/example\.invalid\//);
      if (action === "close") await close.click();
      if (action === "done") await dialog.getByRole("button", { name: "Done" }).click();
      if (action === "leave page") await page.goto("/");
    }
    if (action !== "leave page") await expect.poll(() => handles).toEqual([handle]);
    await expect.poll(alive).toBe(false);
    expect(opened).toHaveLength(action === "close while starting" ? 0 : 1);
  });
}
