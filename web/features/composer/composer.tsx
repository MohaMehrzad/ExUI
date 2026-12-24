"use client";

import clsx from "clsx";
import { ArrowUp, ChevronDown, File as FileIcon, Folder, Paperclip, Square, X } from "lucide-react";
import { useRouter } from "next/navigation";
import { Fragment, useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { useShortcut } from "@/components/shell/shortcuts";
import { Kbd, Menu, Tooltip } from "@/components/ui";
import { api, qs } from "@/lib/api";
import { ASTRA } from "@/lib/agent-team";
import { MODE_CYCLE, MODE_HELP, MODE_LABELS, useModKey } from "@/lib/format";
import { useApp, useCan } from "@/lib/store";
import { prepareImage } from "@/lib/images";
import { errorMessage } from "@/lib/toast";
import type { CommandInfo, FileSuggestion, ImageInput, ModelInfo, QueuedMessage, TeamRun } from "@/lib/types";
import { appCommandHref, appCommands } from "@/features/control/app-commands";

export interface ComposerProps {
  cwd: string | null;
  running?: boolean;
  disabled?: boolean;
  disabledReason?: string;
  placeholder?: string;
  autoFocus?: boolean;
  commands?: CommandInfo[];
  models?: ModelInfo[];
  model?: string | null;
  executorMenu?: {
    label: string;
    defaultSelected: boolean;
    status: string | null;
    routedThroughAntigravity: boolean;
    checking: boolean;
    discoveryFailed: boolean;
    refresh(): void;
    reset(): void;
    unavailable(model: string): boolean;
  };
  permissionMode?: string | null;
  queue?: QueuedMessage[];
  suggestion?: string | null;
  leading?: ReactNode;
  teamBar?: ReactNode;
  activeTeamPhase?: TeamRun["phase"] | null;
  /**
   * Sends the message. Resolve when it was sent (the box clears); reject to keep the text and show the
   * error; reject with `SubmitCancelled` to keep the text quietly (e.g. the user closed a dialog).
   */
  onSubmit(text: string, images: ImageInput[], opts: { now: boolean }): Promise<void> | void;
  /** Keeps the unsent text per key (a session, the home page) across navigation and reloads in this tab. */
  draftKey?: string;
  onInterrupt?(): void;
  onModeChange?(mode: string): void;
  onModelChange?(model: string): void;
  onCancelQueued?(uuid: string): void;
}

type Menu =
  | { kind: "slash"; start: number; query: string; items: CommandInfo[] }
  | { kind: "mention"; query: string; start: number; items: FileSuggestion[] }
  | null;

const EMPTY_COMMANDS: CommandInfo[] = [];

/** Images one message may carry. */
const MAX_IMAGES = 10;

/** Thrown by `onSubmit` when the user backed out (a dialog was closed): the text stays, no error. */
export class SubmitCancelled extends Error {
  constructor() {
    super("cancelled");
    this.name = "SubmitCancelled";
  }
}

const DRAFT_PREFIX = "exui-draft:";

function readDraft(key: string): string {
  try {
    return sessionStorage.getItem(DRAFT_PREFIX + key) ?? "";
  } catch {
    return "";
  }
}

function writeDraft(key: string, text: string) {
  try {
    if (text) sessionStorage.setItem(DRAFT_PREFIX + key, text);
    else sessionStorage.removeItem(DRAFT_PREFIX + key);
  } catch {
    /* storage full or disabled: the draft just isn't kept */
  }
}

const isCoarse = () => typeof matchMedia !== "undefined" && matchMedia("(pointer: coarse)").matches;

const isImageFile = (f: File) => f.type.startsWith("image/") || /\.(heic|heif)$/i.test(f.name);

export function Composer(props: ComposerProps) {
  const { cwd, running, disabled, commands: cliCommands = EMPTY_COMMANDS, queue = [] } = props;
  const router = useRouter();
  const local = useApp((s) => s.me?.remote === false);
  const canSetMode = useCan("session_mode");
  const modeCycle = canSetMode ? MODE_CYCLE : ["plan", "dontAsk"];
  // The CLI's own commands plus the interactive-only ones ExUI shows as pages.
  const commands = useMemo(() => [...cliCommands, ...appCommands(cliCommands)], [cliCommands]);
  const [text, setText] = useState("");
  const [images, setImages] = useState<(ImageInput & { url: string })[]>([]);
  const [menu, setMenu] = useState<Menu>(null);
  const [active, setActive] = useState(0);
  const [sending, setSending] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [dragging, setDragging] = useState(false);
  const history = useRef<string[]>([]);
  // The unsent text survives switching sessions and reloads (this tab only). Restore first, then
  // save: until the restore has happened, saving would wipe the stored draft with "".
  const draftKey = props.draftKey ?? null;
  const [restoredKey, setRestoredKey] = useState<string | null>(null);
  if (draftKey && restoredKey !== draftKey) {
    // Adjusted while rendering (not in an effect), so the restored text shows on the first paint.
    setRestoredKey(draftKey);
    const saved = readDraft(draftKey);
    if (saved) setText(saved);
  }
  useEffect(() => {
    if (draftKey && restoredKey === draftKey) writeDraft(draftKey, text);
  }, [draftKey, restoredKey, text]);
  const modKey = useModKey();
  const ta = useRef<HTMLTextAreaElement>(null);
  useShortcut("composer.focus", () => ta.current?.focus());
  const fileInput = useRef<HTMLInputElement>(null);

  // Auto-grow with the text; the CSS max-height (smaller on short screens) caps it.
  useEffect(() => {
    const el = ta.current;
    if (!el) return;
    el.style.height = "0px";
    el.style.height = `${el.scrollHeight}px`;
  }, [text]);

  useEffect(() => {
    if (props.autoFocus && !isCoarse()) ta.current?.focus();
  }, [props.autoFocus]);

  // Slash commands (at the start) and @-mentions (at the caret).
  const updateMenu = useCallback(
    (value: string, caret: number) => {
      const slash = /^\/([\w:.-]*)$/.exec(value.slice(0, caret));
      const skill = /(?:^|\s)\$([\w:.-]*)$/.exec(value.slice(0, caret));
      if (skill || slash) {
        const q = (skill?.[1] ?? slash?.[1] ?? "").toLowerCase();
        const items = commands
          .filter((c) => !!c.skill === !!skill && c.name.toLowerCase().includes(q))
          .sort((a, b) => Number(!a.name.toLowerCase().startsWith(q)) - Number(!b.name.toLowerCase().startsWith(q)))
          .slice(0, 50);
        setMenu(items.length ? { kind: "slash", start: caret - q.length - 1, query: q, items } : null);
        setActive(0);
        return;
      }
      const mention = /(^|\s)@([^\s@]*)$/.exec(value.slice(0, caret));
      if (mention && cwd) {
        const query = mention[2]!;
        const start = caret - query.length - 1;
        setMenu((m) => ({ kind: "mention", query, start, items: m?.kind === "mention" ? m.items : [] }));
        return;
      }
      setMenu(null);
    },
    [commands, cwd],
  );

  // Fetch file suggestions for the current @query (debounced).
  const mentionQuery = menu?.kind === "mention" ? menu.query : null;
  useEffect(() => {
    if (mentionQuery === null || !cwd) return;
    const t = setTimeout(() => {
      api
        .get<FileSuggestion[]>(`/api/fs/suggest${qs({ cwd, q: mentionQuery })}`)
        .then((items) => setMenu((m) => (m?.kind === "mention" && m.query === mentionQuery ? { ...m, items: items.slice(0, 12) } : m)))
        .catch(() => {});
      setActive(0);
    }, 120);
    return () => clearTimeout(t);
  }, [mentionQuery, cwd]);

  const pick = (index: number) => {
    if (!menu) return;
    if (menu.kind === "slash") {
      const c = menu.items[index];
      if (!c) return;
      const href = !c.skill && appCommandHref(`/${c.name}`, cliCommands, cwd);
      if (href) {
        setText("");
        setMenu(null);
        router.push(href);
        return;
      }
      const token = `${c.skill ? "$" : "/"}${c.name} `;
      const caret = ta.current?.selectionStart ?? text.length;
      setText(text.slice(0, menu.start) + token + text.slice(caret));
      requestAnimationFrame(() => {
        const pos = menu.start + token.length;
        ta.current?.setSelectionRange(pos, pos);
      });
    } else {
      const f = menu.items[index];
      if (!f) return;
      const caret = ta.current?.selectionStart ?? text.length;
      const path = /[\s"\\]/u.test(f.path) ? JSON.stringify(f.path) : f.path;
      const next = `${text.slice(0, menu.start)}@${path}${f.isDir ? "" : " "}${text.slice(caret)}`;
      setText(next);
      requestAnimationFrame(() => {
        const pos = menu.start + path.length + (f.isDir ? 1 : 2);
        ta.current?.setSelectionRange(pos, pos);
      });
    }
    setMenu(null);
    ta.current?.focus();
  };

  const addFiles = async (files: FileList | File[]) => {
    setError(null);
    const list = Array.from(files);
    const pictures = list.filter(isImageFile);
    let room = MAX_IMAGES - images.length;
    const problems: string[] = [];
    if (pictures.length < list.length) problems.push("Only images can be attached; mention other files with @ instead.");
    if (pictures.length > room) problems.push(`A message can carry up to ${MAX_IMAGES} images.`);
    for (const f of pictures) {
      if (room <= 0) break;
      room -= 1;
      try {
        const img = await prepareImage(f);
        setImages((cur) => (cur.length >= MAX_IMAGES ? cur : [...cur, { ...img, url: `data:${img.mediaType};base64,${img.data}` }]));
      } catch (e) {
        problems.push(errorMessage(e));
      }
    }
    if (problems.length) setError(problems.join(" "));
  };

  const submit = async (now = false) => {
    const value = text.trim();
    const href = images.length ? null : appCommandHref(value, cliCommands, cwd);
    if (href) {
      setText("");
      router.push(href);
      return;
    }
    if ((!value && !images.length) || sending || disabled) return;
    setSending(true);
    setError(null);
    try {
      await props.onSubmit(value, images.map(({ mediaType, data }) => ({ mediaType, data })), { now });
      history.current.push(value);
      // A slow acknowledgement must not erase a newer draft or attachment.
      setText((current) => current === text ? "" : current);
      setImages((current) => current.filter((image) => !images.includes(image)));
      setMenu(null);
    } catch (e) {
      if (!(e instanceof SubmitCancelled)) setError(errorMessage(e));
    } finally {
      setSending(false);
    }
  };

  const onKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.nativeEvent.isComposing) return;
    if (menu && menu.items.length) {
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        const n = menu.items.length;
        setActive((a) => (a + (e.key === "ArrowDown" ? 1 : n - 1)) % n);
        return;
      }
      if (e.key === "Tab" || (e.key === "Enter" && !e.shiftKey)) {
        e.preventDefault();
        pick(active);
        return;
      }
    }
    if (e.key === "Escape") {
      if (menu) {
        e.preventDefault();
        setMenu(null);
      } else if (running && props.onInterrupt) {
        e.preventDefault();
        props.onInterrupt();
      }
      return;
    }
    if (e.key === "Tab" && e.shiftKey && props.onModeChange) {
      e.preventDefault();
      const cur = props.permissionMode ?? "default";
      const idx = modeCycle.indexOf(cur === "manual" ? "default" : cur);
      props.onModeChange(modeCycle[(idx + 1) % modeCycle.length]!);
      return;
    }
    if (e.key === "ArrowUp" && !text && history.current.length) {
      e.preventDefault();
      setText(history.current[history.current.length - 1]!);
      return;
    }
    if (e.key === "Enter" && !e.shiftKey && !isCoarse()) {
      e.preventDefault();
      void submit(e.altKey);
    }
  };

  const queued = queue.filter((q) => q.state === "queued" || q.state === "sending");
  const canSend = (!!text.trim() || images.length > 0) && !disabled &&
    !(props.executorMenu?.checking && props.executorMenu.routedThroughAntigravity);
  const mode = props.permissionMode ?? "default";
  const executorMenu = props.executorMenu;
  const modelLabel = useMemo(() => {
    if (executorMenu) return executorMenu.label + (executorMenu.defaultSelected ? " · Default" : "");
    const m = props.models?.find((x) => x.value === props.model);
    return m?.displayName ?? props.model ?? "Model";
  }, [executorMenu, props.models, props.model]);

  return (
    <div className="mx-auto w-full max-w-(--prose-col) px-3 safe-bottom @2xl/workspace:px-4 short:pb-1.5">
      {queued.length > 0 && (
        <div className="mb-2 flex flex-wrap gap-1.5" aria-label="Queued messages">
          {queued.map((q) => (
            <span key={q.uuid} className="glass-raised inline-flex max-w-full items-center gap-1.5 rounded-full border border-edge py-1 pl-3 pr-1 text-[12px] text-fg-muted">
              <span className="text-fg-faint">Queued</span>
              <span className="max-w-[240px] truncate text-fg">{q.preview}</span>
              {props.onCancelQueued && (
                <button type="button" onClick={() => props.onCancelQueued!(q.uuid)} className="rounded-full p-0.5 hover:bg-hover" aria-label="Cancel queued message">
                  <X className="size-3" />
                </button>
              )}
            </span>
          ))}
        </div>
      )}
      <div
        className={clsx(
          "glass-raised relative rounded-pane border transition-colors focus-within:border-edge-strong",
          dragging ? "border-accent" : "border-edge",
          disabled && "opacity-70",
        )}
        onDragOver={(e) => {
          if (e.dataTransfer.types.includes("Files")) {
            e.preventDefault();
            setDragging(true);
          }
        }}
        onDragLeave={() => setDragging(false)}
        onDrop={(e) => {
          e.preventDefault();
          setDragging(false);
          void addFiles(e.dataTransfer.files);
        }}
      >
        {props.teamBar}
        {!props.teamBar && executorMenu && !disabled && (
          executorMenu.status ? (
            <p role="status" className="px-4 pt-2 text-xs text-fg-muted">{executorMenu.status}</p>
          ) : executorMenu.routedThroughAntigravity ? (
            <p className="px-4 pt-2 text-xs text-fg-muted">Native Antigravity session · chat context syncs when switching models.</p>
          ) : props.model === ASTRA ? (
            <p className="px-4 pt-2 text-xs text-fg-muted">Astra will run this message only.</p>
          ) : null
        )}
        {menu && menu.items.length > 0 && (
          <div role="listbox" className="glass-float absolute bottom-full left-0 right-0 mb-2 max-h-[min(18rem,40dvh)] overflow-y-auto rounded-well border border-edge p-1 animate-in">
            {menu.kind === "slash"
              ? menu.items.map((c, i) => (
                  <button
                    key={`${c.skill ? "$" : "/"}${c.name}`}
                    type="button"
                    role="option"
                    aria-selected={i === active}
                    onMouseEnter={() => setActive(i)}
                    onMouseDown={(e) => {
                      e.preventDefault();
                      pick(i);
                    }}
                    className={clsx("flex w-full items-baseline gap-3 rounded-lg px-2.5 py-1.5 text-left", i === active && "bg-subtle")}
                  >
                    <span className="shrink-0 font-mono text-[13px]">{c.skill ? "$" : "/"}{c.name}</span>
                    {c.argumentHint && <span className="max-w-[30%] shrink-0 truncate font-mono text-[11px] text-fg-faint">{c.argumentHint}</span>}
                    <span className="min-w-0 flex-1 truncate text-[12.5px] text-fg-muted">{c.description}</span>
                  </button>
                ))
              : menu.items.map((f, i) => (
                  <button
                    key={f.path}
                    type="button"
                    role="option"
                    aria-selected={i === active}
                    onMouseEnter={() => setActive(i)}
                    onMouseDown={(e) => {
                      e.preventDefault();
                      pick(i);
                    }}
                    className={clsx("flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left font-mono text-[12.5px]", i === active && "bg-subtle")}
                  >
                    {f.isDir ? <Folder className="size-3.5 shrink-0 text-fg-faint" /> : <FileIcon className="size-3.5 shrink-0 text-fg-faint" />}
                    <span className="truncate">{f.path}</span>
                  </button>
                ))}
          </div>
        )}

        {images.length > 0 && (
          <div className="flex flex-wrap gap-2 px-3 pt-3">
            {images.map((img, i) => (
              <div key={i} className="group relative">
                {/* eslint-disable-next-line @next/next/no-img-element */}
                <img src={img.url} alt={`Attachment ${i + 1}`} className="size-16 rounded-lg border border-line object-cover" />
                <button
                  type="button"
                  onClick={() => setImages((cur) => cur.filter((_, k) => k !== i))}
                  className="absolute -right-1.5 -top-1.5 flex size-5 items-center justify-center rounded-full border border-line bg-surface text-fg-muted shadow-sm hover:text-fg"
                  aria-label={`Remove attachment ${i + 1}`}
                >
                  <X className="size-3" />
                </button>
              </div>
            ))}
          </div>
        )}

        <textarea
          ref={ta}
          value={text}
          rows={1}
          disabled={disabled}
          aria-label={props.teamBar ? "Message team" : "Message Codex"}
          placeholder={disabled ? props.disabledReason : (props.suggestion ?? props.placeholder ?? (running ? "Queue a follow-up…" : props.teamBar ? "Ask your team…" : executorMenu?.routedThroughAntigravity ? "Ask Antigravity…" : "Ask Codex…"))}
          onChange={(e) => {
            setText(e.target.value);
            updateMenu(e.target.value, e.target.selectionStart);
          }}
          onKeyDown={onKeyDown}
          onClick={(e) => updateMenu(text, e.currentTarget.selectionStart)}
          onPaste={(e) => {
            const files = Array.from(e.clipboardData.files);
            if (!files.length) return;
            // Pasted images attach; other files (copied in Finder) paste as their text, with a hint.
            if (files.some(isImageFile)) {
              e.preventDefault();
              void addFiles(files);
            } else {
              setError("Only images can be attached; mention other files with @ instead.");
            }
          }}
          className="block max-h-[40dvh] w-full resize-none overflow-y-auto bg-transparent px-4 pb-1 pt-3.5 text-[15px] leading-[1.55] outline-none placeholder:text-fg-faint disabled:cursor-not-allowed short:max-h-[28dvh] short:pt-2"
        />

        <div className="flex flex-wrap items-center gap-1 px-2 pb-2 pt-1">
          <input
            ref={fileInput}
            type="file"
            accept="image/*"
            multiple
            hidden
            onChange={(e) => {
              if (e.target.files) void addFiles(e.target.files);
              e.target.value = "";
            }}
          />
          <Tooltip content="Attach images">
            <button
              type="button"
              disabled={disabled}
              onClick={() => fileInput.current?.click()}
              className="flex size-8 items-center justify-center rounded-lg text-fg-muted hover:bg-subtle hover:text-fg"
              aria-label="Attach images"
            >
              <Paperclip className="size-4" />
            </button>
          </Tooltip>
          {props.leading}
          {props.onModeChange && (
            <Menu.Root>
              <Menu.Trigger asChild>
                <button
                  type="button"
                  className={clsx(
                    "flex h-7 items-center gap-1 rounded-lg px-2 text-[12.5px] transition-colors hover:bg-subtle",
                    mode === "plan" ? "text-accent" : mode === "acceptEdits" ? "text-ok" : mode === "bypassPermissions" ? "text-danger" : "text-fg-muted",
                  )}
                  aria-label={`Permission mode: ${MODE_LABELS[mode] ?? mode}. Shift+Tab to change.`}
                >
                  {MODE_LABELS[mode] ?? mode}
                  <ChevronDown className="size-3 opacity-60" />
                </button>
              </Menu.Trigger>
              <Menu.Content align="start">
                <Menu.Label>Permission mode · ⇧Tab</Menu.Label>
                {(local && canSetMode ? [...modeCycle, "bypassPermissions"] : modeCycle).map((m) => (
                  <Menu.Item key={m} onSelect={() => props.onModeChange!(m)} hint={m === mode ? "✓" : undefined} danger={m === "bypassPermissions"}>
                    <span>
                      <span className="block">{MODE_LABELS[m]}</span>
                      <span className="block whitespace-normal text-[11.5px] text-fg-muted">{MODE_HELP[m]}</span>
                    </span>
                  </Menu.Item>
                ))}
              </Menu.Content>
            </Menu.Root>
          )}
          {props.onModelChange && (executorMenu || !!props.models?.length) && (
            <Menu.Root>
              <Menu.Trigger asChild>
                <button type="button" className={clsx("flex h-7 items-center gap-1 rounded-lg px-2 text-[12.5px] text-fg-muted hover:bg-subtle", props.teamBar ? "max-w-[min(238px,65vw)]" : "max-w-[160px]")} aria-label={props.teamBar ? `Workspace model · ${modelLabel}` : `Model: ${modelLabel}`}>
                  <span className="truncate">{props.teamBar && "Executor · "}{executorMenu?.defaultSelected ? "Neon XHigh · Default" : modelLabel}</span>
                  <ChevronDown className="size-3 shrink-0 opacity-60" />
                </button>
              </Menu.Trigger>
              <Menu.Content align="start" className="max-h-[min(68dvh,var(--radix-dropdown-menu-content-available-height))] w-[min(310px,calc(100vw-1rem))] overflow-y-auto overscroll-contain">
                <Menu.Label>{props.teamBar ? "Workspace model" : "Model"}</Menu.Label>
                {executorMenu && (
                  <Menu.Item onSelect={executorMenu.reset} hint={executorMenu.defaultSelected ? "✓" : undefined}>
                    Use default · Neon XHigh
                  </Menu.Item>
                )}
                {executorMenu?.checking && <Menu.Label>Checking Gemini and Claude availability…</Menu.Label>}
                {executorMenu?.discoveryFailed && !executorMenu.checking && (
                  <Menu.Item onSelect={executorMenu.refresh}>Retry loading Gemini and Claude</Menu.Item>
                )}
                {executorMenu ? ([
                  ["gemini-", "Gemini · Antigravity"],
                  ["claude-", "Claude · Antigravity"],
                  ["gpt-", "GPT · Codex"],
                ] as const).map(([prefix, heading]) => {
                  const entries = props.models?.filter((m) => m.value.startsWith(prefix));
                  if (!entries?.length) return null;
                  return (
                    <Fragment key={prefix}>
                      <Menu.Separator />
                      <Menu.Label>{heading}</Menu.Label>
                      {entries.map((m) => {
                        const unavailable = executorMenu.unavailable(m.value);
                        const selected = m.value === props.model && !executorMenu.defaultSelected;
                        return (
                          <Menu.Item key={m.value} onSelect={() => props.onModelChange!(m.value)} disabled={unavailable}
                            hint={unavailable ? "Unavailable" : selected ? "✓" : m.value === ASTRA ? "One message" : undefined}>
                            <span className="block truncate" title={m.description || m.value}>{m.displayName || m.value}</span>
                          </Menu.Item>
                        );
                      })}
                    </Fragment>
                  );
                }) : props.models?.map((m) => (
                  <Menu.Item key={m.value} onSelect={() => props.onModelChange!(m.value)}
                    hint={m.value === props.model ? "✓" : undefined}>
                    <span className="block truncate" title={m.description || m.value}>{m.displayName ?? m.value}</span>
                  </Menu.Item>
                ))}
              </Menu.Content>
            </Menu.Root>
          )}
          <div className="flex-1" />
          {running && props.onInterrupt && (
            <Tooltip content={<>Stop <Kbd className="ml-1">Esc</Kbd></>}>
              <button
                type="button"
                onClick={props.onInterrupt}
                className="flex size-8 items-center justify-center rounded-full border border-line text-fg hover:bg-subtle"
                aria-label={props.teamBar && props.activeTeamPhase ? "Stop team" : "Stop Codex"}
              >
                <Square className="size-3 fill-current" />
              </button>
            </Tooltip>
          )}
          <Tooltip
            content={
              running ? (
                <>
                  Queue <Kbd className="ml-1">⏎</Kbd>
                  <span className="ml-3">{props.teamBar || (props.activeTeamPhase && props.activeTeamPhase !== "executing") ? "Queue first" : "Send now"}</span> <Kbd className="ml-1">⌥⏎</Kbd>
                </>
              ) : (
                <>
                  Send <Kbd className="ml-1">⏎</Kbd>
                </>
              )
            }
          >
            <button
              type="button"
              onClick={() => void submit(false)}
              disabled={!canSend || sending}
              className={clsx(
                "flex size-8 items-center justify-center rounded-full transition-[background,opacity]",
                canSend ? "bg-fg text-bg hover:opacity-90" : "bg-muted text-fg-faint",
              )}
              aria-label={running ? "Queue message" : "Send message"}
            >
              <ArrowUp className="size-4" strokeWidth={2.4} />
            </button>
          </Tooltip>
        </div>
      </div>
      {error && <p className="mt-1.5 px-1 text-[12.5px] text-danger">{error}</p>}
      <p className="mt-1.5 hidden items-center justify-center gap-3 px-1 text-[11px] text-fg-faint @2xl/workspace:flex short:hidden">
        <span>
          <Kbd>/</Kbd> commands
        </span>
        <span>
          <Kbd>@</Kbd> files
        </span>
        <span>
          <Kbd>⇧Tab</Kbd> mode
        </span>
        <span>
          <Kbd>{modKey}K</Kbd> search
        </span>
      </p>
    </div>
  );
}
