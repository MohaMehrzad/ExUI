"use client";

// Syntax highlighting with shiki's JavaScript regex engine (no WASM: works under the strict CSP),
// rendered through hast → JSX (never dangerouslySetInnerHTML). Languages load on demand.

import { Fragment, jsx, jsxs } from "react/jsx-runtime";
import type { ReactNode } from "react";
import { toJsxRuntime } from "hast-util-to-jsx-runtime";
import type { HighlighterCore } from "shiki/core";

let highlighter: Promise<HighlighterCore> | null = null;
const loaded = new Set<string>();

const ALIASES: Record<string, string> = {
  js: "javascript",
  ts: "typescript",
  sh: "bash",
  shell: "bash",
  zsh: "bash",
  console: "bash",
  py: "python",
  rs: "rust",
  yml: "yaml",
  md: "markdown",
  kt: "kotlin",
  objc: "objective-c",
  "c++": "cpp",
  golang: "go",
  rb: "ruby",
  jsonc: "json",
};

async function getHighlighter(): Promise<HighlighterCore> {
  highlighter ??= (async () => {
    const [{ createHighlighterCore }, { createJavaScriptRegexEngine }] = await Promise.all([
      import("shiki/core"),
      import("shiki/engine/javascript"),
    ]);
    return createHighlighterCore({
      themes: [import("shiki/themes/github-light-high-contrast.mjs"), import("shiki/themes/github-dark.mjs")],
      langs: [],
      engine: createJavaScriptRegexEngine(),
    });
  })();
  return highlighter;
}

export function normalizeLang(lang: string | undefined): string {
  const l = (lang ?? "").toLowerCase().trim();
  return ALIASES[l] ?? l;
}

/** Highlighted blocks kept for re-use (rows scrolled away and back, the same snippet twice). */
const CACHE_ENTRIES = 300;
/** Per language: code → its highlighted tree. Nested maps keep the code string un-copied. */
const cache = new Map<string, Map<string, ReactNode>>();
let cached = 0;

function remember(lang: string, code: string, node: ReactNode) {
  if (cached >= CACHE_ENTRIES) {
    cache.clear();
    cached = 0;
  }
  let byCode = cache.get(lang);
  if (!byCode) cache.set(lang, (byCode = new Map()));
  if (!byCode.has(code)) cached += 1;
  byCode.set(code, node);
}

/** Highlights `code`; resolves to null for unknown languages (render plain text then). */
export async function highlight(code: string, lang: string | undefined): Promise<ReactNode | null> {
  const id = normalizeLang(lang);
  if (!id || id === "text" || id === "plaintext" || code.length > 200_000) return null;
  const hit = cache.get(id)?.get(code);
  if (hit !== undefined) return hit;
  const { bundledLanguages } = await import("shiki/langs");
  const loader = (bundledLanguages as Record<string, () => Promise<unknown>>)[id];
  if (!loader) return null;
  const hl = await getHighlighter();
  if (!loaded.has(id)) {
    await hl.loadLanguage(loader as never);
    loaded.add(id);
  }
  const hast = hl.codeToHast(code, {
    lang: id,
    themes: { light: "github-light-high-contrast", dark: "github-dark" },
    defaultColor: false,
  });
  const node = toJsxRuntime(hast, { Fragment, jsx, jsxs }) as ReactNode;
  remember(id, code, node);
  return node;
}

const EXT_LANG: Record<string, string> = {
  ts: "typescript",
  tsx: "tsx",
  js: "javascript",
  jsx: "jsx",
  mjs: "javascript",
  cjs: "javascript",
  rs: "rust",
  py: "python",
  rb: "ruby",
  go: "go",
  swift: "swift",
  kt: "kotlin",
  java: "java",
  c: "c",
  h: "c",
  cpp: "cpp",
  hpp: "cpp",
  cs: "csharp",
  css: "css",
  scss: "scss",
  html: "html",
  vue: "vue",
  svelte: "svelte",
  json: "json",
  yaml: "yaml",
  yml: "yaml",
  toml: "toml",
  md: "markdown",
  sh: "bash",
  zsh: "bash",
  sql: "sql",
  graphql: "graphql",
  dockerfile: "docker",
  xml: "xml",
  php: "php",
  lua: "lua",
  dart: "dart",
};

export function langFromPath(path: string): string | undefined {
  const name = path.split("/").pop()?.toLowerCase() ?? "";
  if (name === "dockerfile") return "docker";
  if (name === "makefile") return "makefile";
  const ext = name.includes(".") ? name.split(".").pop()! : "";
  return EXT_LANG[ext];
}
