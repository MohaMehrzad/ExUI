import { expect, type Page } from "@playwright/test";
import { openHome, signedInTest as test, startSession, watchConsole } from "./helpers";

const appearance = "/control?section=appearance";
const radio = (page: Page, name: string) => page.getByRole("radio", { name, exact: true });
const writer = (page: Page) => page.getByRole("textbox", { name: "Message Codex" });

declare global {
  interface Window {
    glassProbe: { contexts: WebGL2RenderingContext[]; uploads: number; labels: number; leaks: number };
  }
}

/** Observe the real WebGL path. A mounted but empty canvas is not evidence of a render. */
async function instrument(page: Page) {
  await page.addInitScript(() => {
    const probe: Window["glassProbe"] = { contexts: [], uploads: 0, labels: 0, leaks: 0 };
    window.glassProbe = probe;
    const canvas = HTMLCanvasElement.prototype;
    canvas.getContext = new Proxy(canvas.getContext, {
      apply(target, that, args) {
        const ctx = Reflect.apply(target, that, args);
        if (args[0] === "webgl2" && ctx && !probe.contexts.includes(ctx)) probe.contexts.push(ctx);
        return ctx;
      },
    });
    const gl = WebGL2RenderingContext.prototype;
    gl.texSubImage2D = new Proxy(gl.texSubImage2D, {
      apply(target, that, args) {
        if (args.at(-1) instanceof HTMLCanvasElement) probe.uploads++;
        return Reflect.apply(target, that, args);
      },
    });
    const two = CanvasRenderingContext2D.prototype;
    two.fillText = new Proxy(two.fillText, {
      apply(target, that, args) {
        if (String(args[0]).includes("PRIVATE_CANARY")) probe.leaks++;
        if (["Small", "Medium", "Large"].includes(args[0])) probe.labels++;
        return Reflect.apply(target, that, args);
      },
    });
    two.drawImage = new Proxy(two.drawImage, {
      apply(target, that, args) {
        if (args[0]?.id === "PRIVATE_CANARY") probe.leaks++;
        return Reflect.apply(target, that, args);
      },
    });
  });
}

test("home buttons swell and spring back without triggering an action on drag away", async ({ page }) => {
  const check = watchConsole(page);
  await instrument(page);
  await openHome(page);
  const button = page.getByRole("button", { name: "Explain the project" });
  await expect(button).toHaveAttribute("data-glass-ready", "");
  const resting = (await button.boundingBox())!;
  await button.hover();
  await expect.poll(async () => (await button.boundingBox())!.width).toBeGreaterThan(resting.width + 2);
  await page.mouse.down();
  await page.mouse.move(resting.x - 48, resting.y + resting.height / 2, { steps: 8 });
  await expect.poll(() => button.evaluate((el) => Math.abs(parseFloat(el.style.translate) || 0))).toBeGreaterThan(1);
  await page.mouse.up();
  await expect.poll(async () => Math.abs((await button.boundingBox())!.width - resting.width)).toBeLessThan(.25);
  await expect(writer(page)).toHaveValue("");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  expect(await page.evaluate(() => window.glassProbe.contexts.length)).toBe(1);
  await button.press("Enter");
  await expect(writer(page)).toBeFocused();
  await expect(writer(page)).not.toHaveValue("");
  check();
});

test("the Liquid rim bends a diagnostic stripe while the middle keeps its direction", async ({ page }) => {
  const check = watchConsole(page);
  await page.addInitScript(() => localStorage.setItem("exui-glass", "glass"));
  await openHome(page);
  // For flat 135-degree stripes the color at (x, y) depends only on x + y.
  await page.addStyleTag({ content: `
    .glass-grid {
      background: repeating-linear-gradient(135deg, #133376 0px, #133376 16px, #e3fbff 16px, #e3fbff 32px) !important;
      mask-image: none !important;
    }
  ` });
  await page.setViewportSize({ width: 1200, height: 830 });
  const panel = page.locator(".message-box > .glass-plane[data-glass-ready]");
  await expect.poll(() => panel.evaluate((host) => {
    const canvas = host.querySelector("canvas")!;
    const frame = host.getBoundingClientRect();
    const box = canvas.getBoundingClientRect();
    const ratio = canvas.width / box.width;
    const ctx = canvas.getContext("2d")!;
    const pixels = ctx.getImageData(0, 0, canvas.width, canvas.height).data;
    const sample = (y: number) => {
      const row = Math.floor((frame.top - box.top + y) * canvas.height / box.height);
      const start = Math.round((frame.left - box.left + 192 - y) * ratio);
      const values = Array.from({ length: 128 }, (_, i) => pixels[4 * (row * canvas.width + start + Math.round(i * ratio))]!);
      const low = Math.min(...values);
      const high = Math.max(...values);
      return { contrast: high - low, values: values.map((v) => v > (low + high) / 2) };
    };
    const middle = sample(60);
    const mismatch = (y: number) => sample(y).values.filter((v, i) => v !== middle.values[i]).length;
    return middle.contrast > 30 && mismatch(40) < 16 && mismatch(5) > 25;
  })).toBe(true);
  check();
});

// A transparent CSS value is insufficient if an opaque canvas covers the
// control. Sample the browser's final composite, away from edges and shadows.
async function measureGlass(page: Page, color: string) {
  await page.evaluate(async (background) => {
    const field = document.querySelector("[data-glass-scene]")!;
    const patch = document.getElementById("test-backdrop") ?? document.createElement("div");
    patch.id = "test-backdrop";
    patch.setAttribute("data-glass-skip", "");
    Object.assign(patch.style, { position: "absolute", inset: "0", pointerEvents: "none", zIndex: "-1", background });
    field.append(patch);
    await new Promise<void>((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve())));
  }, color);
  const image = await page.screenshot({ scale: "css", caret: "hide" });
  return page.evaluate(async (data) => {
    const bytes = Uint8Array.from(atob(data), (c) => c.charCodeAt(0));
    const bitmap = await createImageBitmap(new Blob([bytes], { type: "image/png" }));
    const canvas = document.createElement("canvas");
    canvas.width = bitmap.width;
    canvas.height = bitmap.height;
    const ctx = canvas.getContext("2d", { willReadFrequently: true })!;
    ctx.drawImage(bitmap, 0, 0);
    bitmap.close();
    const selectors = [".floating-sidebar", ".new-session", ".usage-strip .liquid", '[aria-label="Session tools"]', ".message-box"];
    return Object.fromEntries(selectors.map((selector) => {
      const { x, y, width, height } = document.querySelector(selector)!.getBoundingClientRect();
      const { data } = ctx.getImageData(x + width * .2, y + height * .3, width * .6, height * .4);
      let blue = 0;
      for (let i = 2; i < data.length; i += 4) blue += data[i]!;
      return [selector, blue / (data.length / 4)] as const;
    }));
  }, image.toString("base64"));
}

test("the shared backdrop shows through floating controls and stops at Solid", async ({ page }) => {
  const check = watchConsole(page);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ colorScheme: "dark" });
  await startSession(page, "Show the floating controls");
  await expect(page.getByRole("button", { name: "Copy code", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Stop Codex" })).toHaveCount(0);
  for (const mode of ["auto", "glass", "solid"]) {
    if (mode !== "auto") {
      await page.evaluate((choice) => localStorage.setItem("exui-glass", choice), mode);
      await page.reload();
    }
    await expect(page.locator("html")).toHaveAttribute("data-glass", mode);
    await expect(writer(page)).toBeVisible();
    await expect(page.locator(".message-box > .glass-plane[data-glass-ready]")).toHaveCount(mode === "solid" ? 0 : 1);
    if (mode !== "solid") {
      await expect(page.locator(".new-session")).toHaveAttribute("data-glass-tone", "dark");
    }
    const warm = await measureGlass(page, "#412517");
    const cool = await measureGlass(page, "#184777");
    for (const [name, value] of Object.entries(cool)) {
      const delta = value - warm[name]!;
      if (mode === "solid") expect(Math.abs(delta), name).toBeLessThan(3);
      else expect(delta, `${mode} ${name}`).toBeGreaterThan(28);
    }
  }
  check();
});

test("optical passes skip drafts, media and portalled content while the lens reads static labels", async ({ page }) => {
  const check = watchConsole(page);
  await instrument(page);
  const external: string[] = [];
  page.on("request", (r) => {
    const url = new URL(r.url());
    if (url.protocol.startsWith("http") && !["127.0.0.1", "localhost"].includes(url.hostname)) external.push(url.hostname);
  });
  await openHome(page);
  await writer(page).fill("PRIVATE_CANARY draft");
  await page.getByRole("button", { name: /^Search/ }).click();
  const dialog = page.getByRole("dialog", { name: "Command palette" });
  await expect(dialog).toBeVisible();
  await expect(page.locator("[data-glass-scene]")).toHaveCSS("filter", /blur\(/);
  await dialog.getByRole("combobox").fill("PRIVATE_CANARY search");
  await expect(page.locator(".message-box > .glass-plane[data-glass-ready]")).toBeVisible();
  const before = await page.evaluate(() => {
    for (const owner of [document.querySelector(".message-box")!, document.querySelector('[role="dialog"]')!, document.body]) {
      const mark = document.createElement("div");
      mark.textContent = "PRIVATE_CANARY text";
      mark.style.cssText = "position:fixed;inset:45% 35% auto;pointer-events:none";
      const drawing = document.createElement("canvas");
      drawing.id = "PRIVATE_CANARY";
      drawing.getContext("2d")!.fillRect(0, 0, 200, 100);
      mark.append(drawing);
      owner.append(mark);
    }
    return window.glassProbe.uploads;
  });
  await page.setViewportSize({ width: 980, height: 716 });
  await expect.poll(() => page.evaluate(() => window.glassProbe.uploads)).toBeGreaterThan(before);
  expect(await page.evaluate(() => window.glassProbe.leaks)).toBe(0);
  await page.goto(appearance);
  await expect(page.locator("[data-glass-scene]")).toHaveCSS("filter", "none");
  const group = page.getByRole("radiogroup", { name: "Code size" });
  await expect(group).toHaveAttribute("data-glass-ready", "");
  await radio(page, "Medium").hover();
  await page.mouse.down();
  await expect(group).toHaveAttribute("data-glass-moving", "");
  await expect.poll(() => page.evaluate(() => window.glassProbe.labels)).toBeGreaterThan(0);
  const target = (await radio(page, "Large").boundingBox())!;
  await page.mouse.move(target.x + target.width / 2, target.y + target.height / 2, { steps: 8 });
  await page.mouse.up();
  await expect(radio(page, "Large")).toBeChecked();
  await expect(radio(page, "Large")).toBeFocused();
  await expect(group).not.toHaveAttribute("data-glass-moving", "");
  await page.keyboard.press("ArrowLeft");
  await expect(radio(page, "Medium")).toBeChecked();
  await expect(radio(page, "Medium")).toBeFocused();
  expect(await page.evaluate(() => window.glassProbe.leaks)).toBe(0);
  expect(external).toEqual([]);
  check();
});

test("wrapped radio groups keep keyboard navigation and do not drag between rows", async ({ page }) => {
  const check = watchConsole(page);
  await page.goto(appearance);
  const group = page.getByRole("radiogroup", { name: "Code size" });
  await expect(group).toHaveCSS("touch-action", "pan-y pinch-zoom");
  await page.setViewportSize({ width: 320, height: 820 });
  await group.scrollIntoViewIfNeeded();
  await expect(group).toHaveCSS("touch-action", "auto");
  await expect(group.locator("canvas")).toHaveCount(1);
  const small = radio(page, "Small");
  const last = radio(page, "Extra large");
  expect((await last.boundingBox())!.y).toBeGreaterThan((await small.boundingBox())!.y);
  await small.click();
  await page.keyboard.press("ArrowLeft");
  await expect(last).toBeFocused();
  await expect(last).toBeChecked();
  await page.keyboard.press("ArrowDown");
  await expect(small).toBeFocused();
  await expect(small).toBeChecked();
  await page.setViewportSize({ width: 1280, height: 820 });
  await expect(group).toHaveCSS("touch-action", "pan-y pinch-zoom");
  await expect(small).toBeChecked();
  check();
});

test("a switch can be dragged to a side and released outside without toggling twice", async ({ page }) => {
  const check = watchConsole(page);
  await page.goto(appearance);
  const toggle = page.getByRole("switch", { name: "Single-letter shortcuts" });
  await toggle.scrollIntoViewIfNeeded();
  await expect(toggle.locator("canvas[data-painted]")).toBeVisible();
  const box = (await toggle.boundingBox())!;
  const y = box.y + box.height / 2;
  const left = box.x + 29;
  const right = box.x + 59;
  async function slide(from: number, to: number, lift = y) {
    await page.mouse.move(from, y);
    await page.mouse.down();
    await page.mouse.move(to, y, { steps: 6 });
    if (lift !== y) await page.mouse.move(to, lift, { steps: 3 });
    await page.mouse.up();
  }
  await slide(right, left);
  await expect(toggle).not.toBeChecked();
  await slide(left, left + 6);
  await expect(toggle).not.toBeChecked();
  await slide(left, right, y - 80);
  await expect(toggle).not.toBeChecked();
  await slide(left, right);
  await expect(toggle).toBeChecked();
  await toggle.press("Space");
  await expect(toggle).not.toBeChecked();
  check();
});

test("all surface modes survive reload and respect system contrast and motion", async ({ page }) => {
  const check = watchConsole(page);
  await page.goto(appearance);
  const search = page.getByPlaceholder("Find a setting");
  const surface = page.locator(".settings-search");
  const area = page.getByRole("radiogroup", { name: "Theme" });
  await expect(surface).toHaveAttribute("data-glass-ready", "");
  await search.fill("theme");
  await page.getByRole("button", { name: "Clear search" }).click();
  await expect(search).toHaveValue("");
  await expect(search).toBeFocused();
  for (const choice of ["Liquid", "Frosted", "Solid", "Auto"]) {
    await radio(page, choice).click();
    await page.reload();
    await expect(radio(page, choice)).toBeChecked();
    if (choice === "Solid") {
      await expect(page.locator("[data-glass-ready], [data-glass-host] canvas, .switch-glass")).toHaveCount(0);
    } else {
      await expect(surface).toHaveAttribute("data-glass-ready", "");
    }
  }
  await expect(area).toHaveCSS("touch-action", "pan-y pinch-zoom");
  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect(area).toHaveCSS("touch-action", "auto");
  await expect(area.locator("canvas")).toHaveCount(1);
  await expect(page.locator(".switch-glass")).toHaveCount(0);
  await page.emulateMedia({ forcedColors: "active" });
  await expect(page.locator("[data-glass-ready], [data-glass-host] canvas, .switch-glass")).toHaveCount(0);
  await radio(page, "Dark").click();
  await expect(radio(page, "Dark")).toBeChecked();
  await page.emulateMedia({ reducedMotion: "no-preference", forcedColors: "none" });
  await expect(area).toHaveCSS("touch-action", "pan-y pinch-zoom");
  check();
});

test("a browser without WebGL retains normal controls and never hides their fills", async ({ page }) => {
  const check = watchConsole(page);
  await page.addInitScript(() => {
    const canvas = HTMLCanvasElement.prototype;
    canvas.getContext = new Proxy(canvas.getContext, {
      apply: (target, that, args) => args[0] === "webgl2" ? null : Reflect.apply(target, that, args),
    });
  });
  await openHome(page);
  await expect(page.locator(".message-box > .glass-plane > canvas")).toHaveCount(1);
  await expect(page.locator("[data-glass-ready]")).toHaveCount(0);
  await page.getByRole("button", { name: "Find a bug" }).click();
  await expect(writer(page)).not.toHaveValue("");
  await page.goto(appearance);
  await radio(page, "Dark").click();
  await expect(radio(page, "Dark")).toBeChecked();
  const toggle = page.getByRole("switch", { name: "Single-letter shortcuts" });
  await expect(toggle.locator(".switch-base")).toBeVisible();
  await toggle.press("Space");
  await expect(toggle).not.toBeChecked();
  await expect(page.locator("[data-glass-ready]")).toHaveCount(0);
  check();
});

test("blocked canvas reads keep a usable switch and do not retry on every frame", async ({ page }) => {
  const check = watchConsole(page);
  await page.addInitScript(() => {
    const ctx = CanvasRenderingContext2D.prototype;
    ctx.getImageData = new Proxy(ctx.getImageData, {
      apply(target, that, args) {
        const canvas = that.canvas as HTMLCanvasElement;
        if (canvas.classList?.contains("switch-glass")) {
          canvas.dataset.reads = String(Number(canvas.dataset.reads ?? 0) + 1);
          throw new DOMException("Read denied", "SecurityError");
        }
        return Reflect.apply(target, that, args);
      },
    });
  });
  await page.goto(appearance);
  const toggle = page.getByRole("switch", { name: "Single-letter shortcuts" });
  await toggle.scrollIntoViewIfNeeded();
  const canvas = toggle.locator("canvas");
  await expect(canvas).toHaveAttribute("data-reads", "1");
  await expect(canvas).toHaveCSS("opacity", "0");
  await expect(toggle.locator(".switch-base")).toBeVisible();
  await toggle.press("Space");
  await expect(toggle).not.toBeChecked();
  await expect(canvas).toHaveAttribute("data-reads", "1");
  check();
});

test("a lost graphics context restores the switch, plain selection and search input", async ({ page }) => {
  const check = watchConsole(page);
  await instrument(page);
  await page.goto(appearance);
  const toggle = page.getByRole("switch", { name: "Single-letter shortcuts" });
  await toggle.scrollIntoViewIfNeeded();
  await expect(toggle.locator("canvas[data-painted]")).toBeVisible();
  await expect(toggle.locator(".switch-base")).toBeHidden();
  await expect(page.locator(".settings-search")).toHaveAttribute("data-glass-ready", "");
  await page.evaluate(() => {
    for (const gl of window.glassProbe.contexts) gl.getExtension("WEBGL_lose_context")!.loseContext();
  });
  await expect(page.locator("[data-glass-ready]")).toHaveCount(0);
  await expect(toggle.locator(".switch-base")).toBeVisible();
  await toggle.click();
  await expect(toggle).not.toBeChecked();
  await radio(page, "Dark").click();
  await expect(radio(page, "Dark")).toBeChecked();
  await page.getByPlaceholder("Find a setting").fill("Appearance");
  await expect(page.getByRole("link", { name: "Appearance" })).toBeVisible();
  check();
});
