// @vitest-environment node
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

// Text must stay readable (WCAG AA, 4.5:1) on every surface, in both themes and with glass on or
// off. Glass panes are translucent, so axe can't measure them: this test composites each pane
// over the darkest and lightest parts of the background field and checks every text colour.

const css = readFileSync(fileURLToPath(new URL("../app/globals.css", import.meta.url)), "utf8");
const AA = 4.5;

type Rgba = [number, number, number, number];

function tokens(selector: string): Record<string, string> {
  const at = css.indexOf(`${selector} {`);
  if (at < 0) throw new Error(`no ${selector} block in globals.css`);
  const body = css.slice(css.indexOf("{", at) + 1, css.indexOf("}", at));
  const out: Record<string, string> = {};
  for (const decl of body.split(";")) {
    const m = decl.match(/^\s*(?:\/\*[\s\S]*?\*\/\s*)*(--[\w-]+)\s*:\s*([\s\S]+?)\s*$/);
    if (m?.[1] && m[2]) out[m[1]] = m[2];
  }
  return out;
}

const light = tokens(":root");
const dark = { ...light, ...tokens('[data-theme="dark"]') };

function parse(value: string): Rgba {
  const hex = value.match(/^#([0-9a-f]{6})$/i);
  if (hex?.[1]) {
    const n = parseInt(hex[1], 16);
    return [(n >> 16) & 255, (n >> 8) & 255, n & 255, 1];
  }
  const rgb = value.match(/^rgba?\(\s*([\d.]+)[\s,]+([\d.]+)[\s,]+([\d.]+)\s*(?:[/,]\s*([\d.]+)\s*)?\)$/);
  if (rgb) return [Number(rgb[1]), Number(rgb[2]), Number(rgb[3]), rgb[4] === undefined ? 1 : Number(rgb[4])];
  throw new Error(`not a colour: ${value}`);
}

function color(theme: Record<string, string>, name: string): Rgba {
  let v = theme[name];
  while (v?.startsWith("var(")) v = theme[v.slice(4, -1).trim()];
  if (!v) throw new Error(`token ${name} is missing`);
  return parse(v);
}

/** `top` drawn over the opaque `bottom` (sRGB, as browsers composite). */
function over(top: Rgba, bottom: Rgba): Rgba {
  const a = top[3];
  const mix = (t: number, b: number) => t * a + b * (1 - a);
  return [mix(top[0], bottom[0]), mix(top[1], bottom[1]), mix(top[2], bottom[2]), 1];
}

function luminance([r, g, b]: Rgba) {
  const ch = (c: number) => ((c /= 255) <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
  return 0.2126 * ch(r) + 0.7152 * ch(g) + 0.0722 * ch(b);
}

function ratio(text: Rgba, bg: Rgba) {
  const l1 = luminance(over(text, bg));
  const l2 = luminance(bg);
  return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
}

const TEXT = ["--fg", "--fg-muted", "--fg-faint", "--accent", "--working", "--warn", "--danger", "--ok"];
const SIGNALS = ["--accent", "--working", "--warn", "--danger", "--ok"];

/** Every opaque colour text can end up on, named for the failure message. */
function surfaces(t: Record<string, string>): [string, Rgba][] {
  const base = color(t, "--field-base");
  const field: [string, Rgba][] = [
    ["field", base],
    ["field+bloom1", over(color(t, "--field-bloom-1"), base)],
    ["field+bloom2", over(color(t, "--field-bloom-2"), base)],
  ];
  const out: [string, Rgba][] = [...field];
  for (const level of ["--pane-glass", "--raised-glass", "--float-glass"]) {
    for (const [name, bg] of field) {
      const face = over(color(t, level), bg);
      out.push([`${level} on ${name}`, face]);
      out.push([`reflection on ${level} on ${name}`, over(color(t, "--lens-light"), face)]);
    }
  }
  // A floating layer can sit over anything, even text of the foreground colour.
  out.push(["--float-glass on --fg content", over(color(t, "--float-glass"), color(t, "--fg"))]);
  // A sheet can cover a black terminal or a white attachment. Apply the
  // background filter, scrim and sheet without relying on backdrop-filter.
  for (const backdrop of [0, 255]) {
    const k = Number(t["--popup-contrast"]);
    const value = ((backdrop - 127.5) * k + 127.5) * Number(t["--popup-brightness"]);
    const channel = Math.min(255, Math.max(0, value));
    const dimmed = over(color(t, "--scrim"), [channel, channel, channel, 1]);
    const face = over(color(t, "--popup-glass"), dimmed);
    out.push([`popup on ${backdrop}`, face]);
    out.push([`reflection on popup on ${backdrop}`, over(color(t, "--lens-light"), face)]);
  }
  for (const solid of ["--pane-solid", "--raised-solid", "--float-solid", "--well"]) out.push([solid, color(t, solid)]);
  const pane = over(color(t, "--pane-glass"), over(color(t, "--field-bloom-1"), base));
  out.push(["--hover on pane", over(color(t, "--hover"), pane)]);
  out.push(["--press on pane", over(color(t, "--press"), pane)]);
  out.push(["--hover on --well", over(color(t, "--hover"), color(t, "--well"))]);
  return out;
}

describe.each([
  ["light", light],
  ["dark", dark],
])("%s theme", (_name, t) => {
  it("every text colour reaches 4.5:1 on every surface", () => {
    const failures: string[] = [];
    for (const [where, bg] of surfaces(t)) {
      for (const text of TEXT) {
        const r = ratio(color(t, text), bg);
        if (r < AA) failures.push(`${text} on ${where}: ${r.toFixed(2)}`);
      }
    }
    expect(failures).toEqual([]);
  });

  it("signal colours stay readable on their own tints", () => {
    const failures: string[] = [];
    for (const [where, bg] of surfaces(t)) {
      for (const sig of SIGNALS) {
        const tint = over(color(t, `${sig}-soft`), bg);
        const r = ratio(color(t, sig), tint);
        if (r < AA) failures.push(`${sig} on ${sig}-soft over ${where}: ${r.toFixed(2)}`);
      }
    }
    expect(failures).toEqual([]);
  });

  it("text on accent buttons is readable", () => {
    expect(ratio(color(t, "--accent-fg"), color(t, "--accent"))).toBeGreaterThanOrEqual(AA);
  });
});
