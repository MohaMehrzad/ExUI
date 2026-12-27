import { expect } from "@playwright/test";
import { mkdirSync, mkdtempSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import { project, root, signedInTest as test, startSession, stopSession } from "./helpers";

test("a pending picture stays with its own message and removing it cancels decoding", async ({ page }) => {
  await startSession(page, "image prepare test");
  const box = page.getByRole("textbox", { name: "Message Codex" });
  const send = page.getByRole("button", { name: "Send message" });
  await expect(send).toBeVisible();
  const payloads: { text: string; images: unknown[] }[] = [];
  page.on("request", (request) => {
    if (request.method() === "POST" && request.url().endsWith("/messages")) payloads.push(request.postDataJSON());
  });
  await page.evaluate(() => {
    window.createImageBitmap = new Proxy(window.createImageBitmap, {
      apply(fn, self, args) {
        return new Promise((resolve) => {
          Reflect.set(window, "finishDecode", () => {
            Reflect.deleteProperty(window, "finishDecode");
            resolve(Reflect.apply(fn, self, args));
          });
        });
      },
    });
  });
  const select = async () => {
    await page.locator("input[type='file']").setInputFiles(join(root, "web/public/icon-192.png"));
    await page.waitForFunction(() => Reflect.has(window, "finishDecode"));
    await expect(page.getByText("Preparing image…")).toBeVisible();
  };
  const finish = () => page.evaluate(() => Reflect.get(window, "finishDecode")());
  await box.fill("photo");
  await select();
  await expect(send).toBeDisabled();
  await box.press("Enter");
  await expect(box).toHaveValue("photo");
  expect(payloads).toHaveLength(0);
  await finish();
  await expect(page.getByAltText("Attachment 1", { exact: true })).toBeVisible();
  await send.click();
  await expect(box).toHaveValue("");
  await expect(send).toBeVisible();
  await box.fill("unrelated");
  await select();
  await page.getByLabel("Remove attachment 1").click();
  await finish();
  await send.click();
  await expect.poll(() => payloads.length).toBe(2);
  expect(payloads.map((p) => [p.text, p.images.length])).toEqual([["photo", 1], ["unrelated", 0]]);
  await expect(page.getByLabel("Remove attachment 1")).toHaveCount(0);
  await expect(send).toBeVisible();
  await box.fill("unsent");
  await page.locator("input[type='file']").setInputFiles({ name: "bad.png", mimeType: "image/png", buffer: Buffer.alloc(0) });
  await page.waitForFunction(() => Reflect.has(window, "finishDecode"));
  await finish();
  await expect(page.getByText(/bad.png can't be read/)).toBeVisible();
  await expect(send).toBeDisabled();
  await box.press("Enter");
  await expect(box).toHaveValue("unsent");
  expect(payloads).toHaveLength(2);
  await page.getByLabel("Remove attachment 1").click();
  await expect(send).toBeEnabled();
});

test("trust cannot be cancelled after launch, and a successful launch clears the saved draft", async ({ page }) => {
  const folder = mkdtempSync(join(dirname(project()), "trust-"));
  const home = "/?cwd=" + encodeURIComponent(folder);
  await page.goto(home);
  const box = page.getByRole("textbox", { name: "Message Codex" });
  await box.fill("held trust");
  await page.getByRole("button", { name: "Send message" }).click();
  const gate = Promise.withResolvers<void>();
  const received = Promise.withResolvers<number>();
  let requests = 0;
  await page.route("**/api/sessions", async (route) => {
    if (route.request().method() !== "POST") return route.continue();
    requests++;
    const response = await route.fetch();
    received.resolve(response.status());
    await gate.promise;
    await route.fulfill({ response });
  });
  const dialog = page.getByRole("dialog", { name: "Trust this folder?" });
  try {
    await dialog.getByRole("button", { name: "Trust and start" }).click();
    expect(await received.promise).toBe(200);
    await expect(dialog.getByRole("button", { name: "Cancel" })).toBeDisabled();
    await page.keyboard.press("Escape");
    await page.mouse.click(8, 8);
    await expect(dialog).toBeVisible();
  } finally {
    gate.resolve();
  }
  await page.waitForURL(/\/s\?id=/);
  await expect(page.getByText("You said:")).toBeVisible();
  expect(requests).toBe(1);
  await page.goto(home);
  await expect(box).toHaveValue("");
});

test("markup remains visible and a missing branch reply warns against resending", async ({ page }) => {
  const html = "<p>sample-html</p>";
  await startSession(page, html);
  const conversation = page.locator("section[aria-label=Conversation]");
  await expect(conversation.getByText("You said:")).toBeVisible();
  await expect(conversation.getByText(html, { exact: true }).first()).toBeVisible();
  await page.reload();
  await expect(conversation.getByRole("button", { name: "Copy message" })).toHaveCount(1);
  const id = new URL(page.url()).searchParams.get("id");
  const result = await page.request.get("/api/sessions/" + id + "/export");
  expect((await result.json()).markdown).toContain("## You\n\n" + html);
  let child: string | undefined;
  await page.route("**/api/sessions/*/fork", async (route) => {
    const response = await route.fetch();
    child = (await response.json()).sessionId;
    await route.abort();
  });
  try {
    await conversation.getByRole("button", { name: "Edit and send as a new branch" }).click();
    await page.getByLabel("Edited message").fill("new text");
    await page.getByRole("button", { name: "Send as new branch" }).click();
    await expect(conversation.getByRole("alert")).toContainText("Check your sessions before retrying");
    expect(child).toBeTruthy();
    await expect(page.getByLabel("Edited message")).toHaveValue("new text");
  } finally {
    if (child) await stopSession(page, child);
  }
});

test("Use resolves the typed folder, and @file ignores stale suggestions", async ({ page }) => {
  const other = join(mkdtempSync(join(dirname(project()), "other-")), basename(project()));
  mkdirSync(other);
  mkdirSync(other + " ");
  await page.goto("/?cwd=" + encodeURIComponent(project()));
  await page.getByRole("button", { name: `Folder: ${basename(project())}`, exact: true }).click();
  await page.getByRole("menuitem", { name: /Browse/ }).click();
  const input = page.getByRole("textbox", { name: "Folder path" });
  await expect(input).toHaveValue(/project$/);
  const use = page.getByRole("button", { name: "Use project", exact: true });
  await input.fill(join(dirname(other), "missing", "project"));
  await use.click();
  await expect(page.getByRole("dialog").getByRole("alert")).toBeVisible();
  await input.fill(other + " ");
  await use.click();
  await expect(input).toBeHidden();
  expect(await page.evaluate(() => localStorage.getItem("exui-last-cwd"))).toBe(other + " ");
  const box = page.getByRole("textbox", { name: "Message Codex" });
  const gate = Promise.withResolvers<void>();
  await page.route("**/api/fs/suggest?*", async (route) => {
    const query = new URL(route.request().url()).searchParams.get("q");
    if (query === "beta") await gate.promise;
    return route.fulfill({ json: [{ path: query + ".txt", isDir: false }] });
  });
  try {
    await box.fill("@alpha");
    await expect(page.getByRole("option", { name: "alpha.txt" })).toBeVisible();
    await box.fill("@beta");
    await box.press("Tab");
    await expect(box).toHaveValue("@beta");
    await expect(page.getByRole("option", { name: "alpha.txt" })).toHaveCount(0);
    await box.press("Enter");
    await expect(box).toHaveValue("@beta");
  } finally {
    gate.resolve();
  }
  await expect(page.getByRole("option", { name: "beta.txt" })).toBeVisible();
  await box.press("Tab");
  await expect(box).toHaveValue("@beta.txt ");
});

test("palette filters actions and never reuses active search results for archives", async ({ page }) => {
  const name = "archived search in a live chat";
  const id = crypto.randomUUID();
  let archiveRequests = 0;
  await page.route("**/api/sessions?*", (r) => {
    const params = new URL(r.request().url()).searchParams;
    if (params.has("archived")) {
      archiveRequests++;
      return r.fulfill({ json: [] });
    }
    if (params.get("q") === "archived") return r.fulfill({ json: [{ sessionId: id, title: name, cwd: project() }] });
    return r.continue();
  });
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "What should we work on?" })).toBeVisible();
  await page.keyboard.press("Meta+k");
  const search = page.getByPlaceholder(/^Search sessions/);
  const palette = page.locator("[cmdk-root]");
  await search.fill("Dark theme");
  await expect(palette.getByText("Dark theme", { exact: true })).toBeVisible();
  await expect(palette.getByText("Light theme", { exact: true })).toHaveCount(0);
  await search.fill("archived");
  await expect(palette).toContainText(name);
  await palette.getByText("Archived sessions", { exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Archived sessions" });
  await expect(dialog.getByText("Nothing archived")).toBeVisible();
  await expect(dialog.getByText(name)).toHaveCount(0);
  expect(archiveRequests).toBeGreaterThan(0);
});

test("external Markdown images open only on request in a separate tab", async ({ page, context }) => {
  await startSession(page, "image link test");
  await expect(page.getByText("You said:")).toBeVisible();
  let requests = 0;
  let referrer: string | undefined;
  await context.route("https://image.invalid/**", async (r) => {
    requests++;
    referrer = r.request().headers().referer;
    await r.fulfill({ path: join(root, "web/public/icon-192.png"), contentType: "image/png" });
  });
  await page.route("**/api/sessions/*/messages**", async (route) => {
    const response = await route.fetch();
    const data = await response.json();
    data.records.push({ type: "assistant", uuid: "link", message: { id: "link", role: "assistant", content: [{ type: "text", text: "![demo](https://image.invalid/demo.png)" }] } });
    await route.fulfill({ response, json: data });
  });
  await page.reload();
  const link = page.getByRole("link", { name: "Open image from image.invalid in a new tab" });
  await expect(link).toBeVisible();
  expect(requests).toBe(0);
  const result = context.waitForEvent("page");
  await link.click();
  const popup = await result;
  await expect.poll(() => popup.locator("img").evaluate((img: HTMLImageElement) => img.naturalWidth)).toBeGreaterThan(0);
  expect(requests).toBe(1);
  expect(referrer).toBeUndefined();
  expect(await popup.evaluate(() => window.opener)).toBeNull();
  await popup.close();
});

test("a dropped launch response warns before retrying the same draft", async ({ page }) => {
  const folder = mkdtempSync(join(dirname(project()), "lost-"));
  await page.goto("/?cwd=" + encodeURIComponent(folder));
  const box = page.getByRole("textbox", { name: "Message Codex" });
  await box.fill("a held launch");
  let id: string | undefined;
  await page.route("**/api/sessions", async (r) => {
    if (r.request().method() !== "POST") return r.continue();
    const response = await r.fetch();
    id = (await response.json()).sessionId;
    await r.abort();
  });
  try {
    await page.getByRole("button", { name: "Send message" }).click();
    await page.getByRole("button", { name: "Trust and start" }).click();
    await expect(page.getByText(/Check your sessions before retrying/)).toBeVisible();
    expect(id).toBeTruthy();
    await expect(box).toHaveValue("a held launch");
  } finally {
    if (id) await stopSession(page, id);
  }
});

test("a second trust request cannot steal a pending action", async ({ page }) => {
  await startSession(page, "original prompt");
  const edit = page.getByRole("button", { name: "Edit and send as a new branch" });
  await expect(edit).toBeVisible();
  const gate = Promise.withResolvers<void>();
  const received = Promise.withResolvers<void>();
  const refused = { status: 409, json: { error: { code: "untrusted_folder", message: "Confirm first" } } };
  await page.route("**/api/sessions/*/fork", async (route) => {
    received.resolve();
    await gate.promise;
    await route.fulfill(refused);
  });
  await page.route("**/api/sessions/*/messages", (route) => route.request().method() === "POST"
    ? route.fulfill(refused) : route.continue());
  await edit.click();
  const editor = page.getByLabel("Edited message");
  await editor.fill("held edit");
  await page.getByRole("button", { name: "Send as new branch" }).click();
  await received.promise;
  const box = page.getByRole("textbox", { name: "Message Codex" });
  const dialog = page.getByRole("dialog", { name: "Trust this folder?" });
  try {
    await box.fill("first confirmation");
    await page.getByRole("button", { name: "Send message" }).click();
    await expect(dialog).toBeVisible();
  } finally {
    gate.resolve();
  }
  await expect(page.getByText(/A folder confirmation is already open/)).toBeAttached();
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(box).toHaveValue("first confirmation");
  await expect(editor).toBeEnabled();
  await expect(editor).toHaveValue("held edit");
  await expect(page.getByRole("button", { name: "Send message" })).toBeEnabled();
});

test("a virtualized edit survives a lost response while offscreen", async ({ page }) => {
  await startSession(page, "real fork anchor");
  await expect(page.getByText("You said:")).toBeVisible();
  await page.route("**/api/sessions/*/messages**", async (route) => {
    const response = await route.fetch();
    const data = await response.json();
    for (let i = 0; i < 100; i++) data.records.push({ type: "user", uuid: "scroll-" + i, message: { role: "user", content: "extra row " + i } });
    await route.fulfill({ response, json: data });
  });
  await page.reload();
  const scroll = page.locator('section[aria-label="Conversation"] [data-virtuoso-scroller]');
  await expect(scroll.getByText("extra row 99", { exact: true })).toBeVisible();
  await scroll.evaluate((e) => e.scrollTop = 0);
  await expect(scroll.getByText("real fork anchor", { exact: true }).first()).toBeVisible();
  const sent = Promise.withResolvers<string>();
  const gate = Promise.withResolvers<void>();
  await page.route("**/api/sessions/*/fork", async (route) => {
    const response = await route.fetch();
    sent.resolve((await response.json()).sessionId);
    await gate.promise;
    await route.abort();
  });
  let child: string | undefined;
  try {
    await scroll.getByRole("button", { name: "Edit and send as a new branch" }).first().click();
    await page.getByLabel("Edited message").fill("held branch");
    await page.getByRole("button", { name: "Send as new branch" }).click();
    child = await sent.promise;
    expect(child).toBeTruthy();
    await scroll.evaluate((e) => e.scrollTop = e.scrollHeight);
    await expect(page.getByLabel("Edited message")).toHaveCount(0);
    gate.resolve();
    await expect(page.getByText(/Check your sessions before retrying/).first()).toBeVisible();
    await scroll.evaluate((e) => e.scrollTop = 0);
    await expect(page.getByLabel("Edited message")).toHaveValue("held branch");
    await expect(scroll.getByRole("alert")).toContainText("Check your sessions before retrying");
  } finally {
    gate.resolve();
    if (child) await stopSession(page, child);
  }
});
