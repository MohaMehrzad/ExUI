"use client";

import clsx from "clsx";
import { AlertTriangle, Check, Ellipsis, ListChecks, MessageCircleQuestion, ShieldQuestion } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { CodeBlock } from "@/components/code-block";
import { Markdown } from "@/components/markdown";
import { Button, Dialog, Kbd } from "@/components/ui";
import { DiffView } from "@/features/chat/diff-view";
import { relPath } from "@/features/chat/tool-call";
import { langFromPath } from "@/lib/highlight";
import { answer } from "@/lib/session-controller";
import { approvalCount, approvalKey, rememberApproval } from "@/lib/approvals";
import { assessRisk, type Risk } from "@/lib/risk";
import { useCan } from "@/lib/store";
import type { PendingInput } from "@/lib/types";

/** Shown instead of buttons this device may not use (the remote policy is View only). */
function NotAllowed({ what }: { what: string }) {
  return <p className="mt-3 text-[12.5px] text-fg-muted">This device is set to View only, so it can&apos;t {what}. Answer on your Mac, or give this device full control there (Control Center → Devices).</p>;
}

const str = (v: unknown) => (typeof v === "string" ? v : "");

/**
 * A card's buttons. On short screens (a phone on its side) the cards scroll in a small box, so the
 * buttons stick to its bottom edge and stay reachable while the preview scrolls behind them.
 */
const ACTIONS = "request-actions mt-3 sticky bottom-0 z-10 -mx-4 -mb-4 rounded-b-[inherit] border-t border-edge bg-(--raised-solid) px-4 py-3 short:mt-2 short:-mb-3 short:py-2";

/** Elements that handle Enter / Escape themselves: a field, a button, a link, a menu row, … */
const OWNS_KEYS =
  "input, textarea, select, button, a[href], summary, [contenteditable=''], [contenteditable='true'], [role=button], [role=link], [role=menuitem], [role=option], [role=tab], [role=radio], [role=checkbox], [role=switch], [role=separator], [role=slider]";

/**
 * Whether Enter / Escape on the page should answer the card on top. Not while focus is on an
 * element that uses those keys itself (Enter on a focused "Deny" button must not allow), and not
 * while a dialog or menu is open.
 */
export function cardMayTakeKey(target: EventTarget | null): boolean {
  if (target instanceof Element && target.closest(OWNS_KEYS)) return false;
  return !document.querySelector('[role="dialog"][data-state="open"], [role="alertdialog"]:not([data-state="closed"]), [role="menu"][data-state="open"]');
}

function suggestionLabel(s: Record<string, unknown>): string | null {
  if (s.type === "agyAlways") return "Always allow with Antigravity";
  if (s.type === "setMode" && s.mode === "acceptEdits") return "Work without prompts in this workspace";
  if (s.type === "setMode" && typeof s.mode === "string") return `Switch to ${s.mode}`;
  if (s.type === "addRules" && Array.isArray(s.rules) && s.rules.length) {
    const r = s.rules[0] as { toolName?: string; ruleContent?: string };
    if (r.toolName === "Bash" && r.ruleContent && s.destination === "userSettings") return `Always allow commands starting with ${r.ruleContent}`;
    const rule = r.ruleContent ? `${r.toolName}(${r.ruleContent})` : (r.toolName ?? "this");
    const where = s.destination === "session" ? " this session" : "";
    return `Always allow ${rule}${where}`;
  }
  if (s.type === "addDirectories") {
    const dirs = Array.isArray(s.directories) ? s.directories.filter((d): d is string => typeof d === "string") : [];
    return dirs.length === 1 ? `Allow access to ${dirs[0]}` : dirs.length > 1 ? `Allow access to ${dirs.length} folders` : "Allow access to this folder";
  }
  return null;
}

/** Why this request deserves a second look, or that it can be undone. */
function RiskNote({ risk }: { risk: Risk }) {
  if (risk.reasons.length === 0) {
    return risk.reversible ? <p className="mt-2 text-[12px] text-fg-faint">Check Changes for available rewind points.</p> : null;
  }
  const danger = risk.level === "danger";
  return (
    <div
      className={clsx(
        "mt-2.5 flex items-start gap-2 rounded-control px-3 py-2 text-[12.5px]",
        danger ? "bg-danger-soft text-fg" : "bg-warn-soft text-fg",
      )}
    >
      <AlertTriangle className={clsx("mt-px size-3.5 shrink-0", danger ? "text-danger" : "text-warn")} aria-hidden />
      <div>
        <span className="sr-only">{danger ? "Hard to undo: " : "Worth a look: "}</span>
        {risk.reasons.join(" · ")}
        {danger && <span className="text-fg-muted"> Use the button to allow this. The Enter shortcut is off.</span>}
      </div>
    </div>
  );
}

function Shell({ icon, title, children, tone = "warn" }: { icon: React.ReactNode; title: React.ReactNode; children: React.ReactNode; tone?: "warn" | "accent" }) {
  return (
    <section
      aria-label="Codex is waiting for you"
      onKeyDownCapture={(e) => {
        if (e.key === "Enter" && e.repeat) e.preventDefault();
      }}
      className={clsx(
        // The one lit edge: a soft ring in the signal colour (an outline, so it never fights the glass shadow).
        "shrink-0 rounded-pane border bg-(--raised-solid) shadow-raised outline-[2px] outline-offset-0 outline-solid wrap-anywhere",
        tone === "warn" ? "border-warn/35 outline-warn/10" : "border-accent/35 outline-accent/10",
      )}
    >
      <header className="flex items-center gap-2.5 px-4 pb-2.5 pt-3.5 short:py-2">
        <span className={clsx("grid size-8 shrink-0 place-items-center rounded-full [&>svg]:size-[17px]", tone === "warn" ? "bg-warn-soft text-warn" : "bg-accent-soft text-accent")}>{icon}</span>
        <h2 className="min-w-0 flex-1 text-base font-semibold leading-snug">{title}</h2>
      </header>
      <div className="rounded-b-[inherit] px-4 pb-4 short:pb-3">{children}</div>
    </section>
  );
}

function PermissionCard({ sessionId, p, cwd, isTop }: { sessionId: string; p: PendingInput; cwd: string | null; isTop: boolean }) {
  const [busy, setBusy] = useState<string | null>(null);
  const sending = useRef(false);
  const isAgy = p.id.startsWith("agy:");
  const [denying, setDenying] = useState(false);
  const denyButton = useRef<HTMLButtonElement>(null);
  const wasDenying = useRef(false);
  useEffect(() => {
    if (!denying && wasDenying.current) denyButton.current?.focus();
    wasDenying.current = denying;
  }, [denying]);
  const [moreOpen, setMoreOpen] = useState(false);
  const [reason, setReason] = useState("");
  const canApprove = useCan("approve");
  const canDeny = useCan("stop");
  const canSendNote = useCan("chat");
  const i = (p.input ?? {}) as Record<string, unknown>;
  const suggestions = (p.suggestions as Record<string, unknown>[]).filter((s) => suggestionLabel(s));
  const always = suggestions.length === p.suggestions.length ? suggestions[0] : undefined;
  const canAllowOnce = canApprove && p.allowOnce !== false;
  const changes = Array.isArray(i.changes) ? i.changes as { path?: string; kind?: { type?: string; move_path?: string }; diff?: string }[] : [];
  // What this could do that's hard to undo (a heuristic; it flags, never decides).
  const risk = useMemo(() => assessRisk(p.toolName, i, cwd), [p.id, cwd]); // eslint-disable-line react-hooks/exhaustive-deps
  const dangerous = risk.level === "danger" || (isAgy && (p.toolName === "Tool" || (p.toolName === "Bash" && !str(i.command))));
  // Allowed the same thing here before? Then Codex's own "always" saves asking again.
  const key = approvalKey(p.toolName, i, always);
  const [timesAllowed] = useState(() => approvalCount(cwd, key));
  const suggestAlways = !!always && !isAgy && !dangerous && timesAllowed >= 2;

  const send = async (kind: string, response: Record<string, unknown>) => {
    if (sending.current) return;
    sending.current = true;
    setBusy(kind);
    try {
      if (await answer(sessionId, p.id, response)) {
        if (kind === "allow") rememberApproval(cwd, key);
      } else {
        sending.current = false;
        setBusy(null);
        setMoreOpen(false);
      }
    } catch (e) {
      sending.current = false;
      setBusy(null);
      throw e;
    }
  };
  const allow = () => canAllowOnce && send("allow", { behavior: "allow" });
  const allowAlways = () => always && send("always", { behavior: "allow", updatedPermissions: suggestions });
  const deny = () => send("deny", { behavior: "deny", message: reason.trim() || "The user declined this action." });

  const lastingGrant = canApprove && always && (
    <>
      <Button
        disabled={!!busy}
        loading={busy === "always"}
        onClick={allowAlways}
        aria-describedby={suggestions.length > 1 ? `grants-${p.id}` : undefined}
        className="max-w-full wrap-anywhere"
      >
        {suggestionLabel(always)}
        {suggestions.length > 1 && <span className="text-fg-muted">+{suggestions.length - 1}</span>}
      </Button>
      {suggestions.length > 1 && (
        <div id={`grants-${p.id}`} className="w-full text-[.825rem] wrap-anywhere text-fg-muted">
          This also grants the following permissions
          <ul className="ml-5 list-disc">{suggestions.slice(1).map((x, index) => <li key={index}>{suggestionLabel(x)}</li>)}</ul>
        </div>
      )}
    </>
  );

  useEffect(() => {
    if (!isTop) return;
    const onKey = (e: KeyboardEvent) => {
      if (busy || denying || moreOpen || e.repeat || e.isComposing || e.defaultPrevented || !cardMayTakeKey(e.target)) return;
      // Something hard to undo is never one keystroke away: it takes a click on Allow.
      if (e.key === "Enter" && !e.shiftKey && !e.metaKey && !e.ctrlKey && !e.altKey && canAllowOnce && !dangerous) {
        e.preventDefault();
        void allow();
      } else if (e.key === "Escape" && canDeny) {
        e.preventDefault();
        setDenying(true);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isTop, busy, denying, moreOpen, p.id, canAllowOnce, canDeny, dangerous]);

  const file = relPath(str(i.file_path) || str(i.notebook_path), cwd);
  let title: React.ReactNode = `Allow ${p.displayName ?? p.toolName}?`;
  let preview: React.ReactNode = null;
  if (p.toolName === "Bash") {
    title = "Run this command?";
    preview = (
      <>
        {str(i.cwd) && <p className="mb-2 break-all font-mono text-xs text-fg-muted">{str(i.cwd)}</p>}
        {str(i.description) && <p className="mb-2 text-[13px] text-fg-muted">{str(i.description)}</p>}
        {str(i.command) ? <CodeBlock code={str(i.command)} lang="bash" maxHeight={180} /> : <p className="text-[13px] text-fg-muted">Codex did not provide the command text.</p>}
        {(i.permissions != null || i.network != null) && <CodeBlock code={JSON.stringify({ permissions: i.permissions, network: i.network }, null, 2)} lang="json" maxHeight={150} />}
      </>
    );
  } else if (p.toolName === "Edit" && Object.hasOwn(i, "changes")) {
    title = "Allow these file changes?";
    preview = changes.length ? (
      <div className="max-h-[36dvh] space-y-2 overflow-y-auto">
        {changes.map((change, index) => (
          <div key={index}>
            <p className="mb-1 break-all font-mono text-xs">
              {str(change.kind?.type)} {relPath(str(change.path), cwd)}
              {change.kind?.move_path && <> → {relPath(str(change.kind.move_path), cwd)}</>}
            </p>
            {str(change.diff) && <CodeBlock code={str(change.diff)} lang="diff" maxHeight={220} />}
          </div>
        ))}
      </div>
    ) : <p className="text-[13px] text-fg-muted">Codex did not supply a patch preview.</p>;
  } else if (p.toolName === "Edit" || p.toolName === "MultiEdit") {
    title = (
      <>
        Edit <span className="font-mono text-[13px]">{file}</span>?
      </>
    );
    const edits =
      p.toolName === "MultiEdit"
        ? (Array.isArray(i.edits) ? (i.edits as { old_string?: unknown; new_string?: unknown }[]) : []).map((e) => ({ old_string: str(e?.old_string), new_string: str(e?.new_string) }))
        : [{ old_string: str(i.old_string), new_string: str(i.new_string) }];
    preview = (
      <div className="space-y-2">
        {edits.map((e, k) => (
          <DiffView key={k} oldText={e.old_string ?? ""} newText={e.new_string ?? ""} maxHeight={220} />
        ))}
      </div>
    );
  } else if (p.toolName === "Write") {
    title = (
      <>
        Create <span className="font-mono text-[13px]">{file}</span>?
      </>
    );
    preview = <CodeBlock code={str(i.content)} lang={langFromPath(file)} maxHeight={220} />;
  } else if (p.toolName === "WebFetch") {
    title = "Fetch this page?";
    preview = <p className="break-all font-mono text-[12.5px] text-fg-muted">{str(i.url)}</p>;
  } else if (p.toolName.startsWith("mcp__")) {
    const [, server, ...tool] = p.toolName.split("__");
    title = (
      <>
        Use <span className="font-medium">{server}</span> · {tool.join("__")}?
      </>
    );
    preview = Object.keys(i).length ? <CodeBlock code={JSON.stringify(i, null, 2)} lang="json" maxHeight={200} /> : null;
  } else if (Object.keys(i).length) {
    preview = <CodeBlock code={JSON.stringify(i, null, 2)} lang="json" maxHeight={200} />;
  }

  return (
    <Shell icon={<ShieldQuestion />} title={title}>
      {p.description && <p className="mb-3 text-[.825rem] whitespace-pre-wrap wrap-anywhere text-fg-muted">{p.description}</p>}
      {preview}
      <RiskNote risk={risk} />
      {(p.decisionReason || p.blockedPath) && (
        <p className="mt-2 text-[12.5px] text-fg-muted">{p.blockedPath ? `Outside the allowed folders: ${p.blockedPath}` : p.decisionReason}</p>
      )}
      {denying ? (
        <form
          className={clsx(ACTIONS, "flex flex-col gap-2 @md/request:flex-row")}
          onSubmit={(e) => {
            e.preventDefault();
            void deny();
          }}
        >
          {canSendNote && <input
            autoFocus
            value={reason}
            onChange={(e) => setReason(e.target.value)}
            placeholder={isAgy ? "Queue a correction after this turn (optional)" : "Tell Codex what to do instead (optional)"}
            aria-label={isAgy ? "Queue a correction for Antigravity after this turn" : "Tell Codex what to do instead"}
            className="h-10 min-w-0 flex-1 rounded-control border border-edge bg-surface px-3 text-sm outline-none focus:border-accent pointer-coarse:text-base"
            onKeyDown={(e) => e.key === "Escape" && setDenying(false)}
          />}
          <div className="flex gap-2">
            <Button type="submit" variant="danger" loading={busy === "deny"}>
              {isAgy && reason.trim() ? "Deny and queue" : "Deny"}
            </Button>
            <Button type="button" variant="ghost" onClick={() => setDenying(false)}>
              Back
            </Button>
          </div>
        </form>
      ) : canApprove || canDeny ? (
        <div className={clsx(ACTIONS, "flex flex-wrap items-center gap-2")}>
          {canApprove && !canAllowOnce && <span className="w-full text-[12.5px] text-fg-muted">Antigravity did not offer a one-time approval.</span>}
          {canAllowOnce && (
            <Button variant={dangerous ? "danger" : "primary"} disabled={!!busy} loading={busy === "allow"} onClick={allow}>
              {p.toolName === "Permissions" ? "Allow for this turn" : "Allow once"} {isTop && !dangerous && <Kbd className="ml-1 border-transparent bg-current/10! text-inherit! max-md:hidden">⏎</Kbd>}
            </Button>
          )}
          {!canAllowOnce && lastingGrant}
          {canDeny && (
            <Button ref={denyButton} variant="secondary" disabled={!!busy} onClick={() => setDenying(true)}>
              Deny {isTop && <Kbd className="ml-1 max-md:hidden">Esc</Kbd>}
            </Button>
          )}
          {canAllowOnce && always && (
            <>
              <Button variant="ghost" className="ml-auto max-sm:px-2" disabled={!!busy} onClick={() => setMoreOpen(true)}
                aria-label="More permission options" title="More permission options" aria-haspopup="dialog">
                <Ellipsis className="size-[18px]" aria-hidden />
                <span className="hidden @lg/request:inline">More permission options</span>
              </Button>
              <Dialog open={moreOpen} onOpenChange={(next) => { if (!busy) setMoreOpen(next); }} hideClose={!!busy}
                title="More permission options" description="This choice allows the current action and changes what can run without asking next time.">
                <div className="flex flex-wrap gap-3 py-2">
                  {suggestAlways && <p className="w-full text-sm text-fg-muted">You’ve allowed this {timesAllowed} times in this folder.</p>}
                  {lastingGrant}
                </div>
                <Button variant="ghost" disabled={!!busy} onClick={() => setMoreOpen(false)} className="mt-2">Back</Button>
              </Dialog>
            </>
          )}
          {!canApprove && <span className="w-full text-[.8rem] text-fg-muted">To approve, use your Mac.</span>}
        </div>
      ) : (
        <NotAllowed what="answer Codex's requests" />
      )}
    </Shell>
  );
}

interface Question {
  question: string;
  header?: string;
  multiSelect?: boolean;
  id?: string;
  isSecret?: boolean;
  isOther?: boolean;
  options?: { label: string; value?: string; description?: string }[] | null;
  fieldType?: "string" | "integer" | "number" | "array" | "boolean";
  description?: string;
  required?: boolean;
  format?: string;
  minimum?: number;
  maximum?: number;
  minLength?: number;
  maxLength?: number;
  minItems?: number;
  maxItems?: number;
}

function fieldError(q: Question, selected: string[], raw: string): string {
  const text = raw.trim();
  if (!selected.length && !text && q.required === false) return "";
  if (q.multiSelect) {
    if (q.minItems != null && selected.length < q.minItems) return `Select at least ${q.minItems}.`;
    if (q.maxItems != null && selected.length > q.maxItems) return `Select at most ${q.maxItems}.`;
  }
  if (!selected.length && !text && q.fieldType !== "array") return "Required";
  if (q.fieldType === "integer" || q.fieldType === "number") {
    const integer = q.fieldType === "integer";
    const pattern = integer ? /^-?(?:0|[1-9]\d*)$/ : /^-?(?:0|[1-9]\d*)(?:\.\d+)?(?:[eE][+-]?\d+)?$/;
    if (!pattern.test(text) || !Number.isFinite(Number(text))) return integer ? "Enter a whole number." : "Enter a number.";
    if (q.minimum != null && Number(text) < q.minimum) return `Enter at least ${q.minimum}.`;
    if (q.maximum != null && Number(text) > q.maximum) return `Enter at most ${q.maximum}.`;
  }
  if (q.fieldType === "string") {
    const value = selected[0] ?? raw;
    const n = Array.from(value).length;
    if (q.minLength != null && n < q.minLength) return `Enter at least ${q.minLength} characters.`;
    if (q.maxLength != null && n > q.maxLength) return `Enter at most ${q.maxLength} characters.`;
    if (q.format === "email" && !/^[^\s@]+@[^\s@]+$/.test(value)) return "Enter an email address.";
    if (q.format === "uri" && (/\s/.test(value) || !URL.canParse(value))) return "Enter an absolute URI.";
    if (q.format === "date" && (!/^\d{4}-\d{2}-\d{2}$/.test(value) || !Number.isFinite(Date.parse(value)) || new Date(value).toISOString().slice(0, 10) !== value)) return "Enter a date as YYYY-MM-DD.";
    if (q.format === "date-time" && (!/T.+(?:Z|[+-]\d\d:\d\d)$/i.test(value) || !Number.isFinite(Date.parse(value)))) return "Enter a date and time with a time zone.";
  }
  return "";
}

function QuestionCard({ sessionId, p }: { sessionId: string; p: PendingInput }) {
  const fields = (p.input as { questions?: Question[] } | null)?.questions;
  const questions = (Array.isArray(fields) ? fields : []).map((q) => ({
    ...q,
    // Native request_user_input distinguishes questions by ID even when their labels match.
    key: `field:${q.id || q.question}`,
    options: Array.isArray(q.options) ? q.options : [],
  }));
  const [picked, setPicked] = useState<Record<string, string[]>>({});
  const [other, setOther] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState(false);
  const canAnswer = useCan("approve");
  const canSkip = useCan("stop");
  const errors = questions.map((q) => fieldError(q, picked[q.key] ?? [], other[q.key] ?? ""));
  const complete = questions.length > 0 && !errors.some(Boolean);

  const toggle = (q: (typeof questions)[number], label: string) => {
    if (!q.multiSelect) setOther((cur) => ({ ...cur, [q.key]: "" }));
    setPicked((cur) => {
      const was = cur[q.key] ?? [];
      const next = q.multiSelect ? (was.includes(label) ? was.filter((l) => l !== label) : [...was, label]) : q.required === false && was.includes(label) ? [] : [label];
      return { ...cur, [q.key]: next };
    });
  };

  const submit = async () => {
    if (busy || !complete) return;
    const answers: Record<string, string | string[]> = Object.create(null);
    for (const q of questions) {
      const values = [...(picked[q.key] ?? [])];
      const o = q.isSecret || q.fieldType === "string" ? other[q.key] : (other[q.key] ?? "").trim();
      if (o && (q.isSecret || o.trim())) values.push(o);
      if (q.required === false && !values.length) continue;
      answers[q.id ?? q.question] = q.fieldType === "array" ? values : values.join(", ");
    }
    setBusy(true);
    await answer(sessionId, p.id, { behavior: "allow", updatedInput: { ...(p.input as object), answers } });
    setBusy(false);
  };

  return (
    <Shell icon={<MessageCircleQuestion />} title={questions.length === 1 ? questions[0]!.question : "Codex has a few questions"} tone="accent">
      {p.description && <p className="mb-3 text-[.825rem] whitespace-pre-wrap wrap-anywhere text-fg-muted">{p.description}</p>}
      <div className="max-h-[48dvh] space-y-4 overflow-y-auto">
        {questions.map((q, index) => (
          <fieldset key={q.key}>
            {questions.length > 1 && <legend className="mb-1.5 text-[13.5px] font-medium">{q.question}</legend>}
            {questions.length === 1 && <legend className="sr-only">{q.question}</legend>}
            {q.fieldType && (
              <p className="mb-1 text-[12.5px] text-fg-muted">
                {q.required ? "Required" : "Optional"} · {q.format ?? q.fieldType}
                {q.header && q.header !== q.question && ` · ${q.header}`}
                {q.description && ` · ${q.description}`}
              </p>
            )}
            <div className="grid gap-1.5">
              {q.options.map((o) => {
                const value = o.value ?? o.label;
                const on = (picked[q.key] ?? []).includes(value);
                return (
                  <button
                    key={value}
                    type="button"
                    role={q.multiSelect ? "checkbox" : "radio"}
                    aria-checked={on}
                    onClick={() => toggle(q, value)}
                    className={clsx(
                      "flex items-start gap-2.5 rounded-well border px-3 py-2 text-left transition-colors pointer-coarse:py-3",
                      on ? "border-accent bg-accent-soft" : "border-edge hover:bg-hover",
                    )}
                  >
                    <span
                      className={clsx(
                        "mt-0.5 flex size-4 shrink-0 items-center justify-center border",
                        q.multiSelect ? "rounded" : "rounded-full",
                        on ? "border-accent bg-accent text-accent-fg" : "border-line-strong",
                      )}
                      aria-hidden
                    >
                      {on && <Check className="size-3" />}
                    </span>
                    <span>
                      <span className="block text-[13.5px] font-medium">{o.label}</span>
                      {o.description && <span className="block text-[12.5px] text-fg-muted">{o.description}</span>}
                    </span>
                  </button>
                );
              })}
              {(!q.options.length || q.isOther !== false) && <input
                type={q.isSecret ? "password" : "text"}
                autoComplete="off"
                aria-required={q.required}
                aria-invalid={!!errors[index] && errors[index] !== "Required"}
                value={other[q.key] ?? ""}
                onChange={(e) => {
                  const next = e.target.value;
                  if (!q.multiSelect && next) setPicked((cur) => ({ ...cur, [q.key]: [] }));
                  setOther((cur) => ({ ...cur, [q.key]: next }));
                }}
                placeholder={q.options.length ? "Something else…" : "Your answer…"}
                className="h-10 min-w-0 rounded-control border border-edge bg-surface px-3 text-sm outline-none focus:border-accent pointer-coarse:text-base"
                aria-label={`${q.options.length ? "Other answer" : "Answer"} for: ${q.question}`}
              />}
              {errors[index] && errors[index] !== "Required" && <p role="alert" className="text-[12.5px] text-danger">{errors[index]}</p>}
            </div>
          </fieldset>
        ))}
      </div>
      {canAnswer || canSkip ? (
        <div className={clsx(ACTIONS, "flex gap-2")}>
          {canAnswer && (
            <Button variant="primary" disabled={!complete} loading={busy} onClick={submit}>
              Answer
            </Button>
          )}
          {canSkip && (
            <Button variant="ghost" onClick={() => answer(sessionId, p.id, { behavior: "deny", message: "The user chose not to answer." })}>
              Skip
            </Button>
          )}
        </div>
      ) : (
        <NotAllowed what="answer Codex's questions" />
      )}
    </Shell>
  );
}

function PlanCard({ sessionId, p }: { sessionId: string; p: PendingInput }) {
  const plan = str((p.input as { plan?: string })?.plan);
  const [feedback, setFeedback] = useState("");
  const [mode, setModeState] = useState<"choose" | "revise">("choose");
  const [busy, setBusy] = useState<string | null>(null);
  const canAllow = useCan("approve");
  const canApprove = useCan("session_mode") && canAllow;
  const canStop = useCan("stop");
  const canRevise = useCan("chat") && canStop;
  const approve = async (thenMode: string, key: string) => {
    setBusy(key);
    await answer(sessionId, p.id, { behavior: "allow" }, thenMode);
    setBusy(null);
  };
  return (
    <Shell icon={<ListChecks />} title="Ready to start? Here's the plan" tone="accent">
      <div className="glass-pane max-h-[min(42dvh,40rem)] overflow-y-auto rounded-well border border-edge px-4 py-3 short:max-h-[30dvh]">
        <Markdown text={plan || "_(no plan text)_"} />
      </div>
      {mode === "revise" && canRevise ? (
        <form
          className="mt-3 space-y-2"
          onSubmit={async (e) => {
            e.preventDefault();
            setBusy("revise");
            await answer(sessionId, p.id, { behavior: "deny", message: feedback.trim() || "Keep planning." });
            setBusy(null);
          }}
        >
          <textarea
            autoFocus
            value={feedback}
            onChange={(e) => setFeedback(e.target.value)}
            rows={3}
            placeholder="What should change?"
            className="w-full resize-none rounded-control border border-edge bg-surface px-3 py-2 text-[13.5px] outline-none focus:border-edge-strong"
          />
          <div className="flex gap-2">
            <Button type="submit" variant="primary" loading={busy === "revise"}>
              Send feedback
            </Button>
            <Button type="button" variant="ghost" onClick={() => setModeState("choose")}>
              Back
            </Button>
          </div>
        </form>
      ) : canApprove || canStop ? (
        <div className={clsx(ACTIONS, "flex flex-wrap gap-2")}>
          {canApprove && (
            <Button variant="secondary" disabled={!!busy} loading={busy === "auto"} onClick={() => approve("acceptEdits", "auto")}>
              Approve without prompts
            </Button>
          )}
          {canApprove && (
            <Button variant="primary" disabled={!!busy} loading={busy === "manual"} onClick={() => approve("default", "manual")}>
              Approve in workspace
            </Button>
          )}
          {canStop && (
            <Button variant="ghost" disabled={!!busy} loading={busy === "stop"} onClick={async () => {
              setBusy("stop");
              await answer(sessionId, p.id, { behavior: "deny" });
              setBusy(null);
            }}>
              Decline plan
            </Button>
          )}
          {canRevise && (
            <Button variant="ghost" disabled={!!busy} onClick={() => setModeState("revise")}>
              Keep planning
            </Button>
          )}
        </div>
      ) : (
        <NotAllowed what="approve plans" />
      )}
    </Shell>
  );
}

/** Everything Codex is waiting on, oldest first; the oldest gets keyboard shortcuts. */
export function InputCards({ sessionId, pending, cwd }: { sessionId: string; pending: PendingInput[]; cwd: string | null }) {
  const sorted = useMemo(() => [...pending].sort((a, b) => a.createdAt - b.createdAt), [pending]);
  const ref = useRef<HTMLDivElement>(null);
  const first = sorted[0];
  useEffect(() => {
    ref.current?.scrollIntoView({ block: "nearest" });
  }, [first?.id]);
  if (!first) return null;
  return (
    <div key={first.id} ref={ref} className="pending-input @container/request mx-auto flex w-full max-w-(--prose-col) flex-col gap-2 overflow-y-auto px-3 pb-2.5 pt-1 @2xl/workspace:px-4 short:pb-1" aria-live="polite">
      {sorted.length > 1 && <p className="text-[12px] text-fg-faint">{sorted.length} requests waiting</p>}
      {sorted.slice(0, 1).map((p) =>
        p.kind === "question" ? (
          <QuestionCard key={p.id} sessionId={sessionId} p={p} />
        ) : p.kind === "plan" ? (
          <PlanCard key={p.id} sessionId={sessionId} p={p} />
        ) : (
          <PermissionCard key={p.id} sessionId={sessionId} p={p} cwd={cwd} isTop />
        ),
      )}
    </div>
  );
}
