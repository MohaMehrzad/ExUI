"use client";

// A real terminal (xterm.js) attached to a PTY on the Mac: the interactive Codex TUI for
// anything the chat view doesn't cover (/config, /mcp, /plugin, login, …), or a shell.

import { Minus, SquareTerminal, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { isAppKeyInTerminal } from "@/components/shell/shortcuts";
import { IconButton } from "@/components/ui";
import { api } from "@/lib/api";
import { errorMessage, toast } from "@/lib/toast";

function cssVar(name: string): string {
  return getComputedStyle(document.documentElement).getPropertyValue(name).trim();
}

/**
 * A CSS colour in a form xterm accepts: hex as is, `rgb(r g b / a)` as `rgba(r, g, b, a)`.
 * (xterm silently falls back to its own default for anything it can't parse.)
 */
export function xtermColor(css: string): string {
  const v = css.trim();
  if (/^#[0-9a-f]{3,8}$/i.test(v)) return v;
  const m = v.match(/^rgba?\(\s*([\d.]+)[\s,]+([\d.]+)[\s,]+([\d.]+)\s*(?:[/,]\s*([\d.]+%?)\s*)?\)$/i);
  if (!m) return v;
  const alpha = m[4] === undefined ? 1 : m[4].endsWith("%") ? parseFloat(m[4]) / 100 : Number(m[4]);
  return `rgba(${m[1]}, ${m[2]}, ${m[3]}, ${alpha})`;
}

/** The terminal sits in a solid well (a transparent xterm costs rendering speed). */
function themeFromCss() {
  return {
    background: xtermColor(cssVar("--well")),
    foreground: xtermColor(cssVar("--fg")),
    cursor: xtermColor(cssVar("--fg")),
    cursorAccent: xtermColor(cssVar("--well")),
    selectionBackground: xtermColor(cssVar("--selection")),
  };
}

/** Half a point above the code size: terminal glyphs read smaller than code in a block. */
const fontSizeFromCss = () => (parseFloat(cssVar("--code-size")) || 12.5) + 0.5;

/** Wait this long after the last size change before telling the PTY (a drag fires many). */
const RESIZE_SETTLE_MS = 80;
/** Reconnecting after a dropped connection: the first wait, the longest, and when to stop trying. */
const RECONNECT_FIRST_MS = 500;
const RECONNECT_MAX_MS = 8000;
const RECONNECT_ATTEMPTS = 8;

export function TerminalView({ ptyId, onExit }: { ptyId: string; onExit?(code: number): void }) {
  const host = useRef<HTMLDivElement>(null);
  const exitRef = useRef(onExit);
  useEffect(() => {
    exitRef.current = onExit;
  });
  const [status, setStatus] = useState<"connecting" | "reconnecting" | "open" | "closed">("connecting");
  // Bumped by the Reconnect button after automatic retries gave up.
  const [manualRetry, setManualRetry] = useState(0);
  const reconnect = useRef<() => void>(() => {});

  useEffect(() => {
    let disposed = false;
    let cleanup = () => {};
    (async () => {
      const [{ Terminal }, { FitAddon }, { WebLinksAddon }] = await Promise.all([
        import("@xterm/xterm"),
        import("@xterm/addon-fit"),
        import("@xterm/addon-web-links"),
      ]);
      if (disposed || !host.current) return;
      const term = new Terminal({
        // xterm measures glyphs itself, so it needs the resolved family name, not a CSS variable.
        fontFamily: `${cssVar("--font-geist-mono") || "ui-monospace"}, Menlo, monospace`,
        fontSize: fontSizeFromCss(),
        lineHeight: 1.25,
        cursorBlink: true,
        allowProposedApi: false,
        scrollback: 5000,
        // Programs pick their own colours; keep whatever they choose readable on our background.
        minimumContrastRatio: 4.5,
        theme: themeFromCss(),
      });
      const fit = new FitAddon();
      term.loadAddon(fit);
      term.loadAddon(new WebLinksAddon((_e, uri) => window.open(uri, "_blank", "noopener,noreferrer")));
      // App shortcuts (⌃` back to the chat, ⌃. for the panel) go to the app, not the program.
      term.attachCustomKeyEventHandler((e) => !isAppKeyInTerminal(e));
      term.open(host.current);
      fit.fit();
      term.focus();

      const encoder = new TextEncoder();
      let ws: WebSocket | null = null;
      let sent = { cols: 0, rows: 0 };
      let settle = 0;
      let exited = false;
      let attempts = 0;
      let retryTimer = 0;
      let wasOpen = false;
      const sendResize = () => {
        if (ws?.readyState !== WebSocket.OPEN || (term.cols === sent.cols && term.rows === sent.rows)) return;
        sent = { cols: term.cols, rows: term.rows };
        ws.send(JSON.stringify({ type: "resize", ...sent }));
      };
      const refit = () => {
        try {
          fit.fit();
        } catch {
          return; // detached
        }
        clearTimeout(settle);
        settle = window.setTimeout(sendResize, RESIZE_SETTLE_MS);
      };
      // The PTY keeps running on the Mac when the connection drops (sleep, Wi-Fi change). Attaching
      // again replays its recent output, so the screen is cleared first and redrawn from that.
      const connect = () => {
        if (disposed) return;
        window.clearTimeout(retryTimer);
        setStatus(wasOpen ? "reconnecting" : "connecting");
        const sock = new WebSocket(`${location.protocol === "https:" ? "wss" : "ws"}://${location.host}/api/terminals/${ptyId}/ws`);
        sock.binaryType = "arraybuffer";
        ws = sock;
        let first = true;
        sock.onopen = () => {
          attempts = 0;
          wasOpen = true;
          setStatus("open");
          sent = { cols: 0, rows: 0 };
          sendResize();
        };
        sock.onmessage = (e) => {
          if (typeof e.data === "string") {
            try {
              const msg = JSON.parse(e.data) as { type: string; code?: number };
              if (msg.type === "exit") {
                exited = true;
                term.write(`\r\n\x1b[2m[process exited with code ${msg.code ?? 0}]\x1b[0m\r\n`);
                exitRef.current?.(msg.code ?? 0);
              }
            } catch {
              /* ignore */
            }
            return;
          }
          if (first) {
            first = false;
            term.reset();
          }
          term.write(new Uint8Array(e.data as ArrayBuffer));
        };
        sock.onclose = () => {
          if (ws !== sock || disposed) return;
          setStatus("closed");
          if (exited || attempts >= RECONNECT_ATTEMPTS) return;
          const wait = Math.min(RECONNECT_MAX_MS, RECONNECT_FIRST_MS * 2 ** attempts);
          attempts += 1;
          retryTimer = window.setTimeout(connect, wait);
        };
      };
      reconnect.current = () => {
        attempts = 0;
        connect();
      };
      const onWake = () => {
        if (document.visibilityState === "visible" && ws?.readyState === WebSocket.CLOSED && !exited) reconnect.current();
      };
      document.addEventListener("visibilitychange", onWake);
      window.addEventListener("online", onWake);
      connect();
      const dataSub = term.onData((d) => ws?.readyState === WebSocket.OPEN && ws.send(encoder.encode(d)));
      const ro = new ResizeObserver(refit);
      ro.observe(host.current);
      // Theme and code size can change while the terminal is open.
      const prefs = new MutationObserver(() => {
        term.options.theme = themeFromCss();
        term.options.fontSize = fontSizeFromCss();
        refit();
      });
      prefs.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme", "data-code-size"] });
      cleanup = () => {
        clearTimeout(settle);
        window.clearTimeout(retryTimer);
        document.removeEventListener("visibilitychange", onWake);
        window.removeEventListener("online", onWake);
        prefs.disconnect();
        ro.disconnect();
        dataSub.dispose();
        ws?.close();
        term.dispose();
      };
    })();
    return () => {
      disposed = true;
      cleanup();
    };
  }, [ptyId]);

  useEffect(() => {
    if (manualRetry) reconnect.current();
  }, [manualRetry]);

  return (
    <div className="well relative h-full min-h-0">
      <div ref={host} className="h-full" aria-label="Terminal" />
      {(status === "reconnecting" || status === "closed") && (
        <div className="absolute right-3 top-2 flex items-center gap-2 rounded bg-hover px-2 py-0.5 text-[11px] text-fg-muted" role="status">
          {status === "reconnecting" ? "Reconnecting…" : "Disconnected"}
          {status === "closed" && (
            <button type="button" className="font-medium text-accent hover:underline" onClick={() => setManualRetry((n) => n + 1)}>
              Reconnect
            </button>
          )}
        </div>
      )}
    </div>
  );
}

/**
 * A terminal in the session dock. Hide keeps the process running (and the session held by it);
 * Close ends the process.
 */
export function TerminalPanel({
  ptyId,
  title,
  subtitle,
  onClose,
  onHide,
  onExit,
}: {
  ptyId: string;
  title: string;
  subtitle?: string;
  onClose(): void;
  onHide?(): void;
  onExit?(code: number): void;
}) {
  const close = async () => {
    try {
      await api.del(`/api/terminals/${ptyId}`);
    } catch (error) {
      toast.error("Couldn’t close terminal", errorMessage(error));
      return;
    }
    onClose();
  };
  return (
    <div className="well flex h-full min-h-0 flex-col">
      <div className="flex h-9 shrink-0 items-center gap-2 border-b border-well-edge pl-3 pr-1.5 text-[12px] text-fg-muted">
        <SquareTerminal className="size-3.5 shrink-0 text-fg-faint" aria-hidden />
        <span className="min-w-0 truncate font-medium text-fg">{title}</span>
        {subtitle && <span className="min-w-0 truncate text-fg-faint">{subtitle}</span>}
        <div className="flex-1" />
        {onHide && (
          <IconButton label="Hide terminal" size="sm" onClick={onHide}>
            <Minus className="size-4" />
          </IconButton>
        )}
        <IconButton label="Close terminal" size="sm" onClick={close}>
          <X className="size-4" />
        </IconButton>
      </div>
      <div className="min-h-0 flex-1">
        <TerminalView ptyId={ptyId} onExit={onExit} />
      </div>
    </div>
  );
}
