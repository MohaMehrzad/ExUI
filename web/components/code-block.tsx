"use client";

import { Check, Copy } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { highlight, normalizeLang } from "@/lib/highlight";

export function useCopy(): [boolean, (text: string) => void] {
  const [copied, setCopied] = useState(false);
  const copy = (text: string) => {
    navigator.clipboard?.writeText(text).then(
      () => {
        setCopied(true);
        setTimeout(() => setCopied(false), 1400);
      },
      () => {},
    );
  };
  return [copied, copy];
}

/**
 * While Codex streams a code block it changes every frame; highlighting the whole block each time
 * costs O(length) on the main thread per frame. At most this often, the highlight catches up.
 */
const HIGHLIGHT_EVERY_MS = 250;

/** A code block: plain text immediately, highlighted once the grammar has loaded. */
export function CodeBlock({ code, lang, maxHeight = 480, bare }: { code: string; lang?: string; maxHeight?: number; bare?: boolean }) {
  const [html, setHtml] = useState<ReactNode | null>(null);
  const [copied, copy] = useCopy();
  const lastRun = useRef(0);
  useEffect(() => {
    let alive = true;
    // The first highlight runs at once; later ones (a growing block) wait for the throttle window.
    const wait = Math.max(0, lastRun.current + HIGHLIGHT_EVERY_MS - Date.now());
    const timer = setTimeout(() => {
      lastRun.current = Date.now();
      highlight(code, lang)
        .then((node) => alive && setHtml(node))
        .catch(() => {});
    }, wait);
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  }, [code, lang]);
  const label = normalizeLang(lang);
  return (
    <div className={bare ? "group relative" : "well code-breakout group relative overflow-hidden rounded-well border border-well-edge"}>
      {!bare && (
        <div className="flex h-8 items-center justify-between border-b border-well-edge px-3 text-[11px] text-fg-faint">
          <span className="font-mono">{label || "text"}</span>
          <button
            type="button"
            onClick={() => copy(code)}
            className="inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-fg-faint opacity-70 transition-opacity hover:bg-hover hover:text-fg group-hover:opacity-100 pointer-coarse:opacity-100"
            aria-label="Copy code"
          >
            {copied ? <Check className="size-3.5" /> : <Copy className="size-3.5" />}
            {copied ? "Copied" : "Copy"}
          </button>
        </div>
      )}
      <div className="overflow-auto" style={{ maxHeight }}>
        <div className="code-text min-w-fit px-3.5 py-3 [&_pre]:!bg-transparent [&_pre]:whitespace-pre">
          {html ?? <pre className="whitespace-pre">{code}</pre>}
        </div>
      </div>
    </div>
  );
}
