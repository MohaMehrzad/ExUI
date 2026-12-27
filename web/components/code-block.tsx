"use client";

import { Check, Copy } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { highlight, normalizeLang } from "@/lib/highlight";

export function useCopy(): [boolean, (text: string) => void, string | null] {
  const [copied, setCopied] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const ticket = useRef(0);
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => {
    ticket.current++;
    window.clearTimeout(timer.current);
  }, []);
  const copy = async (text: string) => {
    const request = ++ticket.current;
    window.clearTimeout(timer.current);
    setError(null);
    setCopied(false);
    try {
      await navigator.clipboard.writeText(text);
      if (ticket.current !== request) return;
      setCopied(true);
      timer.current = window.setTimeout(() => setCopied(false), 1600);
    } catch {
      if (ticket.current === request) setError("Clipboard unavailable. Select the text and copy it manually.");
    }
  };
  return [copied, copy, error];
}

/**
 * While Codex streams a code block it changes every frame; highlighting the whole block each time
 * costs O(length) on the main thread per frame. At most this often, the highlight catches up.
 */
const HIGHLIGHT_EVERY_MS = 250;

/** A code block: plain text immediately, highlighted once the grammar has loaded. */
export function CodeBlock({ code, lang, maxHeight = 480, bare }: { code: string; lang?: string; maxHeight?: number; bare?: boolean }) {
  const [html, setHtml] = useState<ReactNode | null>(null);
  const [copied, copy, copyError] = useCopy();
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
        <div className="flex min-h-9 items-center justify-between gap-2 border-b border-well-edge px-3 text-xs text-fg-muted">
          <span className="truncate font-mono">{label || "text"}</span>
          <button
            type="button"
            onClick={() => copy(code)}
            className="inline-flex min-h-8 shrink-0 items-center gap-1 rounded-lg px-2 text-fg-muted transition-colors hover:bg-hover hover:text-fg pointer-coarse:min-h-11"
            aria-live="polite" aria-label={copied ? "Copied code" : "Copy code"}
          >
            {copied ? <Check className="size-3.5" /> : <Copy className="size-3.5" />}
            {copied ? "Copied" : "Copy"}
          </button>
        </div>
      )}
      {copyError && <p role="alert" className="px-3 py-1 text-xs text-danger">{copyError}</p>}
      <div className="overflow-auto" style={{ maxHeight }}>
        <div className="code-text min-w-fit px-3.5 py-3 [&_pre]:!bg-transparent [&_pre]:whitespace-pre">
          {html ?? <pre className="whitespace-pre">{code}</pre>}
        </div>
      </div>
    </div>
  );
}
