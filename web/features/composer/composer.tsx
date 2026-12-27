"use client";

import clsx from "clsx";
import { ArrowUp, BookOpen, Bug, ChevronDown, Eye, File as FileIcon, Folder, ListChecks, Paperclip, ShieldCheck, SlidersHorizontal, Square, X } from "lucide-react";
import { useRouter } from "next/navigation";
import { Fragment, useEffect, useId, useMemo, useRef, useState, type ReactNode } from "react";
import { ButtonGlass, GlassPanel } from "@/components/glass";
import { useShortcut } from "@/components/shell/shortcuts";
import { Button, Kbd, Menu, Spinner, Tooltip } from "@/components/ui";
import { api, qs } from "@/lib/api";
import { ASTRA } from "@/lib/agent-team";
import { MODE_CYCLE, MODE_HELP, MODE_LABELS } from "@/lib/format";
import { useApp, useCan } from "@/lib/store";
import type { Delivery } from "@/lib/session-reducer";
import { prepareImage } from "@/lib/images";
import { errorMessage } from "@/lib/toast";
import type { CommandInfo, FileSuggestion, ImageInput, ModelInfo, QueuedMessage, TeamRun } from "@/lib/types";
import { appCommandHref, appCommands } from "@/features/control/app-commands";

export interface ComposerProps {
  cwd: string | null;
  running?: boolean;
  disabled?: boolean;
  disabledReason?: string;
  changingSettings?: boolean;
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
  recovery?: Delivery[];
  forgetRecovery?(uuid: string): void;
  suggestion?: string | null;
  home?: boolean;
  folder?: ReactNode;
  tools?: ReactNode;
  effortPicker?: ReactNode;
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
  | { kind: "mention"; query: string; cwd: string; start: number; loading: boolean; items: FileSuggestion[] }
  | null;

const EMPTY_COMMANDS: CommandInfo[] = [];

/** Images one message may carry. */
const MAX_IMAGES = 10;

const EXAMPLES = [
  { icon: BookOpen, label: "Explain the project", text: "Explain what this project does in plain language. Which files should I read first, and why? Don’t change anything yet." },
  { icon: Bug, label: "Find a bug", text: "Look for a bug that could affect a user. Explain how to reproduce it and suggest a fix. Wait for my approval before editing files." },
  { icon: ListChecks, label: "Plan a change", text: "Help me plan a change to this project. Ask me what I want to change, then outline the steps and how to test them. Don’t edit any files yet." },
];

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

type Attachment = { id: number; image?: ImageInput; error?: string };

function QueuedMessages({ queue, cancel }: { queue: QueuedMessage[]; cancel?: ComposerProps["onCancelQueued"] }) {
  const queued = queue.filter((q) => q.state === "queued" || q.state === "sending");
  if (!queued.length) return null;
  return (
    <div className="queued-messages mb-2 flex gap-1.5 overflow-x-auto py-1" role="group" aria-label="Queued messages">
      {queued.map((q) => (
        <span key={q.uuid} className="glass-raised inline-flex max-w-full shrink-0 items-center gap-1.5 rounded-full border border-edge py-1 pl-3 pr-1 text-[12px] text-fg-muted">
          <span className="text-fg-faint">Queued</span>
          <span className="max-w-[240px] truncate text-fg">{q.preview}</span>
          {cancel && (
            <button type="button" onClick={() => cancel(q.uuid)} className="grid size-7 shrink-0 place-items-center rounded-full hover:bg-hover pointer-coarse:size-10" aria-label="Cancel queued message">
              <X className="size-3" />
            </button>
          )}
        </span>
      ))}
    </div>
  );
}

const VIEW_MODES = ["plan", "dontAsk"];

function ModeSelector({ mode, onChange, keyboard }: { mode: string; onChange(mode: string): void; keyboard?: boolean }) {
  const local = useApp((s) => s.me?.remote === false);
  const canSetMode = useCan("session_mode");
  const modeCycle = canSetMode ? MODE_CYCLE : VIEW_MODES;
  return (
    <Menu.Root>
      <Menu.Trigger asChild>
        <button
          type="button"
          className={clsx(
            "compose-chip permission-chip",
            mode === "plan" ? "text-accent" : mode === "acceptEdits" ? "text-ok" : mode === "bypassPermissions" ? "text-danger" : "text-fg-muted",
          )}
          title={MODE_HELP[mode]}
          aria-label={`Permission mode: ${MODE_LABELS[mode] ?? mode}${keyboard ? ". Shift+Tab to change." : ""}`}
        >
          <ShieldCheck className="size-4 shrink-0" aria-hidden />
          <span>{MODE_LABELS[mode] ?? mode}</span>
          <ChevronDown className="size-3 opacity-60" aria-hidden />
        </button>
      </Menu.Trigger>
      <Menu.Content align="start" className="w-[min(345px,calc(100vw-1rem))]">
        <Menu.Label>{keyboard ? "Permission mode · ⇧Tab" : "Switch to a more restrictive mode"}</Menu.Label>
        {(local && canSetMode ? [...modeCycle, "bypassPermissions"] : modeCycle).map((m) => (
          <Menu.Item key={m} onSelect={() => onChange(m)} hint={m === mode ? "✓" : undefined} danger={m === "bypassPermissions"}>
            <span>
              <span className="block">{MODE_LABELS[m]}</span>
              <span className="block whitespace-normal text-[11.5px] text-fg-muted">{MODE_HELP[m]}</span>
            </span>
          </Menu.Item>
        ))}
      </Menu.Content>
    </Menu.Root>
  );
}

function SessionViewer({ queue, onCancelQueued, permissionMode, onModeChange, onInterrupt, running, activeTeamPhase }: ComposerProps) {
  return (
    <div className="composer mx-auto w-full max-w-(--prose-col) px-3 safe-bottom @2xl/workspace:px-4 short:pb-1.5">
      <QueuedMessages queue={queue ?? []} cancel={onCancelQueued} />
      <div className="liquid flex flex-wrap items-center gap-x-1 gap-y-1 rounded-well p-1.5 pl-3" role="group" aria-label="View-only controls">
        <GlassPanel />
        <span className="mr-auto flex items-center gap-1.5 py-1 text-xs font-medium text-fg-muted">
          <Eye className="size-4 shrink-0" aria-hidden /> View only
        </span>
        {onModeChange && <ModeSelector mode={permissionMode ?? "default"} onChange={onModeChange} />}
        {running && onInterrupt && (
          <Button size="sm" variant="secondary" onClick={onInterrupt} aria-label={activeTeamPhase ? "Stop team" : "Stop Codex"}>
            <Square className="size-3 fill-current" aria-hidden /> Stop
          </Button>
        )}
      </div>
    </div>
  );
}

export function Composer(props: ComposerProps) {
  const canChat = useCan("chat");
  if (!canChat) return <SessionViewer {...props} />;
  // Late decodes and send acknowledgements belong to the original draft.
  return <DraftComposer key={props.draftKey ?? ""} {...props} />;
}

function DraftComposer(props: ComposerProps) {
  const { cwd, running, disabled, commands: cliCommands = EMPTY_COMMANDS, queue = [] } = props;
  const router = useRouter();
  const modeCycle = useCan("session_mode") ? MODE_CYCLE : VIEW_MODES;
  // The CLI's own commands plus the interactive-only ones ExUI shows as pages.
  const commands = useMemo(() => [...cliCommands, ...appCommands(cliCommands)], [cliCommands]);
  const [text, setValue] = useState("");
  const revision = useRef(0);
  const setText = (value: string) => {
    revision.current++;
    setValue(value);
  };
  const [images, setImages] = useState<Attachment[]>([]);
  const nextImage = useRef(0);
  const selected = useRef<Attachment[]>([]);
  const updateImages = (next: Attachment[]) => {
    selected.current = next;
    setImages(next);
  };
  const [openMenu, setMenu] = useState<Menu>(null);
  const menu = openMenu?.kind === "mention" && openMenu.cwd !== cwd ? null : openMenu;
  const submitting = useRef(false);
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
    if (saved) setValue(saved);
  }
  useEffect(() => {
    if (draftKey && restoredKey === draftKey) writeDraft(draftKey, text);
  }, [draftKey, restoredKey, text]);
  const [optionsOpen, setOptionsOpen] = useState(false);
  // Switching to solo moves the team editor's trigger into the narrow toolbar.
  // Keep it reachable so the user can undo that choice without hunting for it.
  const teamMode = !!props.teamBar;
  const [previousTeam, setPreviousTeam] = useState(teamMode);
  if (previousTeam !== teamMode) {
    setPreviousTeam(teamMode);
    if (!teamMode) setOptionsOpen(true);
  }
  const optionsButton = useRef<HTMLButtonElement>(null);
  const optionsId = useId();
  const suggestionsId = useId();
  const suggestions = useRef<HTMLDivElement>(null);
  const needsFolder = props.home && !cwd;
  const hasSuggestions = !!menu?.items.length;
  const ta = useRef<HTMLTextAreaElement>(null);
  useShortcut("composer.focus", () => ta.current?.focus());
  const fileInput = useRef<HTMLInputElement>(null);
  const bar = useRef<HTMLDivElement>(null);

  // Short screens can scroll the chat pane when the keyboard, an expanded menu,
  // or attachments leave too little space. Reveal the controls the user just opened.
  useEffect(() => {
    const toolbar = bar.current;
    const pane = toolbar?.closest<HTMLElement>(".session-chat, .start-page");
    if (!pane || !toolbar || (!optionsOpen && !images.length)) return;
    const reveal = () => {
      const area = pane.getBoundingClientRect();
      const row = toolbar.getBoundingClientRect();
      if (row.bottom > area.bottom) pane.scrollTop += row.bottom - area.bottom + 6;
    };
    reveal();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(reveal);
    observer.observe(pane);
    observer.observe(toolbar);
    return () => observer.disconnect();
  }, [optionsOpen, images.length]);

  // Auto-grow with the text; the CSS max-height (smaller on short screens) caps it.
  useEffect(() => {
    const el = ta.current;
    if (!el) return;
    const grow = () => {
      el.style.height = "0px";
      el.style.height = `${el.scrollHeight}px`;
    };
    grow();
    if (typeof ResizeObserver === "undefined") return;
    let width = el.clientWidth;
    const observer = new ResizeObserver(() => {
      if (width === el.clientWidth) return;
      width = el.clientWidth;
      grow();
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, [text, props.placeholder, props.disabledReason, props.suggestion]);

  useEffect(() => {
    const list = suggestions.current;
    const item = list?.children[active];
    if (!(item instanceof HTMLElement) || !list) return;
    if (item.offsetTop < list.scrollTop) list.scrollTop = item.offsetTop;
    else if (item.offsetTop + item.offsetHeight > list.scrollTop + list.clientHeight) {
      list.scrollTop = item.offsetTop + item.offsetHeight - list.clientHeight;
    }
  }, [active, menu]);

  useEffect(() => {
    if (props.autoFocus && !isCoarse()) ta.current?.focus();
  }, [props.autoFocus]);

  // Slash commands (at the start) and @-mentions (at the caret).
  const updateMenu = (value: string, caret: number) => {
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
      setMenu((m) => m?.kind === "mention" && m.query === query && m.cwd === cwd
        ? { ...m, start }
        : { kind: "mention", query, cwd, start, loading: true, items: [] });
      setActive(0);
      return;
    }
    setMenu(null);
  };

  // Fetch file suggestions for the current @query (debounced).
  const mentionQuery = menu?.kind === "mention" ? menu.query : null;
  useEffect(() => {
    if (mentionQuery === null || !cwd) return;
    let current = true;
    const apply = (items: FileSuggestion[]) => {
      if (!current) return;
      setMenu((m) => m?.kind === "mention" && m.query === mentionQuery && m.cwd === cwd
        ? { ...m, loading: false, items: items.slice(0, 12) } : m);
    };
    const t = setTimeout(() => {
      api.get<FileSuggestion[]>(`/api/fs/suggest${qs({ cwd, q: mentionQuery })}`).then(apply, () => apply([]));
    }, 120);
    return () => { current = false; clearTimeout(t); };
  }, [mentionQuery, cwd]);

  const pick = (index: number) => {
    if (!menu) return;
    const caret = ta.current?.selectionStart ?? text.length;
    if (caret !== ta.current?.selectionEnd) {
      setMenu(null);
      return;
    }
    if (menu.kind === "slash") {
      const c = menu.items[index];
      if (!c) return;
      const prefix = (c.skill ? "$" : "/") + menu.query;
      if (text.slice(menu.start, caret).toLowerCase() !== prefix) {
        setMenu(null);
        return;
      }
      const href = !c.skill && appCommandHref(`/${c.name}`, cliCommands, cwd);
      if (href) {
        if (text.slice(caret).trim() || selected.current.length) {
          setMenu(null);
          setError("Use this command on its own to open Control Center. Your message and attachments are still here.");
          return;
        }
        setText("");
        setMenu(null);
        router.push(href);
        return;
      }
      const token = `${c.skill ? "$" : "/"}${c.name} `;
      setText(text.slice(0, menu.start) + token + text.slice(caret));
      requestAnimationFrame(() => {
        const pos = menu.start + token.length;
        ta.current?.setSelectionRange(pos, pos);
      });
    } else {
      const f = menu.items[index];
      if (!f) return;
      if (menu.cwd !== cwd || text.slice(menu.start, caret) !== "@" + menu.query) {
        setMenu(null);
        return;
      }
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
    if (disabled) return;
    const room = MAX_IMAGES - selected.current.length;
    const slots = pictures.slice(0, room).map((file) => ({ file, id: nextImage.current++ }));
    updateImages([...selected.current, ...slots.map(({ id }) => ({ id }))]);
    if (pictures.length < list.length) setError("Only images can be attached. Mention other files with @ instead.");
    if (pictures.length > room) setError(`A message can carry up to ${MAX_IMAGES} images.`);
    for (const { id, file } of slots) {
      if (!selected.current.some((item) => item.id === id)) continue;
      let result: Attachment;
      try {
        result = { id, image: await prepareImage(file) };
      } catch (e) {
        result = { id, error: errorMessage(e) };
      }
      // Removing an attachment while decoding cancels this exact slot.
      updateImages(selected.current.map((item) => item.id === id ? result : item));
    }
  };

  const submit = async (now = false) => {
    const submitted = revision.current;
    const batch = selected.current;
    const ready = batch.flatMap((item) => item.image ? [item.image] : []);
    if (ready.length !== batch.length || submitting.current || disabled || props.changingSettings ||
        (props.executorMenu?.checking && props.executorMenu.routedThroughAntigravity)) return;
    const value = text.trim();
    const href = batch.length ? null : appCommandHref(value, cliCommands, cwd);
    if (href) {
      setText("");
      router.push(href);
      return;
    }
    if (!value && !batch.length) return;
    submitting.current = true;
    setSending(true);
    setError(null);
    try {
      await props.onSubmit(value, ready, { now });
      history.current.push(value);
      // The next draft owns its suggestions, even if the user typed the same text again.
      if (submitted === revision.current) {
        // Home can unmount during successful navigation, before its save effect.
        if (draftKey && readDraft(draftKey) === text) writeDraft(draftKey, "");
        setText("");
        setMenu(null);
      }
      updateImages(selected.current.filter((image) => !batch.includes(image)));
    } catch (e) {
      if (!(e instanceof SubmitCancelled)) setError(errorMessage(e));
    } finally {
      submitting.current = false;
      setSending(false);
    }
  };

  const onKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.nativeEvent.isComposing) return;
    // A held Enter may have just moved focus here from an example or another control.
    if (e.key === "Enter" && e.repeat && !e.shiftKey) {
      e.preventDefault();
      return;
    }
    if (menu?.kind === "mention" && menu.loading && !e.shiftKey && (e.key === "Enter" || e.key === "Tab")) {
      e.preventDefault();
      return;
    }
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
      } else if (optionsOpen && optionsButton.current?.offsetWidth) {
        e.preventDefault();
        setOptionsOpen(false);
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

  const canSend = (!!text.trim() || images.length > 0) && images.every((img) => !!img.image) && !disabled && !props.changingSettings &&
    !(props.executorMenu?.checking && props.executorMenu.routedThroughAntigravity);
  const mode = props.permissionMode ?? "default";
  const executorMenu = props.executorMenu;
  const modelLabel = useMemo(() => {
    if (executorMenu) return executorMenu.defaultSelected ? "Neon XHigh · Default" : executorMenu.label;
    const m = props.models?.find((x) => x.value === props.model);
    return m?.displayName ?? props.model ?? "Model";
  }, [executorMenu, props.models, props.model]);

  return (
    <div className={clsx("composer mx-auto w-full px-3 safe-bottom @2xl/workspace:px-4 short:pb-1.5", !props.home && "max-w-(--prose-col)")}
      data-home={props.home || undefined} data-needs-folder={needsFolder || undefined} data-expanded={optionsOpen}>

      {!!props.recovery?.length && (
        <div className="mb-2 max-h-32 overflow-auto" aria-label="Recover messages">
          {props.recovery.map((draft) => {
            const occupied = !!text || images.length > 0;
            return (
              <div className="flex items-center gap-2 py-1 text-[13px]" key={draft.uuid}>
                <div className="min-w-0 flex-1">
                  <div className="font-medium text-warn">
                    {draft.state === "cancelled" ? "Message cancelled" : "Delivery unknown. Check the chat before retrying."}
                  </div>
                  <p className="truncate">{draft.text}</p>
                  {draft.images.length > 0 && <p>{draft.images.length} {draft.images.length === 1 ? "image" : "images"}</p>}
                  {occupied && <p className="text-fg-muted">Finish your current draft first.</p>}
                </div>
                <button type="button" disabled={disabled || occupied || sending} className="shrink-0 rounded-control px-2 py-1 font-medium text-accent hover:bg-hover disabled:opacity-50"
                  onClick={() => {
                    if (text || selected.current.length || submitting.current) return;
                    setText(draft.text);
                    updateImages(draft.images.map((image) => ({ id: nextImage.current++, image })));
                    props.forgetRecovery?.(draft.uuid);
                    ta.current?.focus();
                  }}>
                  Restore draft
                </button>
                <button type="button" aria-label="Discard cancelled draft" className="shrink-0 rounded-control p-1 hover:bg-hover"
                  onClick={() => props.forgetRecovery?.(draft.uuid)}><X className="size-4" /></button>
              </div>
            );
          })}
        </div>
      )}
      <QueuedMessages queue={queue} cancel={props.onCancelQueued} />
      <div
        className={clsx(
          "liquid message-box",
          dragging && "ring-2 ring-accent",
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
        <GlassPanel />
        {props.teamBar}
        {!props.teamBar && executorMenu && !disabled && (
          executorMenu.status ? (
            <p role="status" className="px-4 pt-2 text-xs text-fg-muted">{executorMenu.status}</p>
          ) : executorMenu.routedThroughAntigravity ? (
            <p className="px-4 pt-2 text-xs text-fg-muted">Native Antigravity session · chat context syncs when switching models.</p>
          ) : props.model === ASTRA ? (
            <p className="px-4 pt-2 text-xs text-fg-muted">Astra stays selected until you change the model.</p>
          ) : null
        )}
        {menu && hasSuggestions && (
          <div ref={suggestions} id={suggestionsId} role="listbox" aria-label={menu.kind === "slash" ? "Commands" : "Files"}
            className="glass-float absolute bottom-full left-0 right-0 z-10 mb-2 max-h-[min(16rem,32dvh)] overflow-y-auto overscroll-contain rounded-well border border-edge p-1.5 animate-in">
            {menu.kind === "slash"
              ? menu.items.map((c, i) => (
                  <button
                    key={`${c.skill ? "$" : "/"}${c.name}`}
                    type="button"
                    id={suggestionsId + "-" + i}
                    role="option"
                    tabIndex={-1}
                    aria-selected={i === active}
                    onMouseMove={() => setActive(i)}
                    onMouseDown={(e) => e.preventDefault()}
                    onClick={() => pick(i)}
                    className={clsx("flex min-h-9 w-full items-baseline gap-2 rounded-control px-2.5 py-2 text-left pointer-coarse:min-h-11", i === active && "bg-subtle")}
                  >
                    <span className="max-w-[60%] shrink-0 truncate font-mono text-[13px]">{c.skill ? "$" : "/"}{c.name}</span>
                    {c.argumentHint && <span className="max-w-[30%] shrink-0 truncate font-mono text-[11px] text-fg-faint">{c.argumentHint}</span>}
                    <span className="min-w-0 flex-1 truncate text-[12.5px] text-fg-muted">{c.description}</span>
                  </button>
                ))
              : menu.items.map((f, i) => (
                  <button
                    key={f.path}
                    type="button"
                    id={suggestionsId + "-" + i}
                    role="option"
                    tabIndex={-1}
                    aria-selected={i === active}
                    onMouseMove={() => setActive(i)}
                    onMouseDown={(e) => e.preventDefault()}
                    onClick={() => pick(i)}
                    className={clsx("flex min-h-9 w-full items-center gap-2 rounded-control px-2.5 py-2 text-left font-mono text-[12.5px] pointer-coarse:min-h-11", i === active && "bg-subtle")}
                  >
                    {f.isDir ? <Folder className="size-3.5 shrink-0 text-fg-faint" /> : <FileIcon className="size-3.5 shrink-0 text-fg-faint" />}
                    <span className="truncate">{f.path}</span>
                  </button>
                ))}
          </div>
        )}

        {images.length > 0 && (
          <div role="group" aria-label="Attachments" className="draft-images flex gap-3 overflow-x-auto overscroll-x-contain px-3 pt-3 pb-1">
            {images.map((img, i) => (
              <div key={img.id} className="group relative max-w-full shrink-0">
                {img.image ? (
                  // eslint-disable-next-line @next/next/no-img-element
                  <img src={`data:${img.image.mediaType};base64,${img.image.data}`} alt={`Attachment ${i + 1}`} className="size-16 rounded-xl border border-edge object-cover" />
                ) : (
                  <div role={img.error ? "alert" : "status"} className={clsx("flex min-h-16 max-w-52 items-center rounded-lg border border-line p-2 text-xs", img.error ? "text-danger" : "text-fg-muted")}>
                    {img.error ? `${img.error} Remove this attachment to continue.` : "Preparing image…"}
                  </div>
                )}
                <button
                  type="button"
                  onClick={() => updateImages(selected.current.filter((item) => item.id !== img.id))}
                  className="absolute -right-1.5 -top-1.5 flex size-7 pointer-coarse:size-9 items-center justify-center rounded-full border border-line bg-surface text-fg-muted shadow-sm hover:text-fg"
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
          aria-describedby={props.home && !disabled ? "start-guide" : undefined}
          aria-autocomplete="list"
          aria-haspopup="listbox"
          aria-controls={hasSuggestions ? suggestionsId : undefined}
          aria-activedescendant={hasSuggestions ? suggestionsId + "-" + active : undefined}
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
          className="message-input"
        />

        <div className="compose-toolbar" ref={bar} onKeyDown={(e) => {
          if (e.key === "Escape" && optionsOpen && optionsButton.current?.offsetWidth && e.currentTarget.contains(e.target as Node)) {
            e.preventDefault();
            setOptionsOpen(false);
            optionsButton.current.focus();
          }
        }}>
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
              className="compose-icon attach-button"
              aria-label="Attach images"
            >
              <Paperclip className="size-[17px]" aria-hidden />
            </button>
          </Tooltip>
          {props.folder}
          {(props.onModeChange || props.tools || (props.home && (props.onModelChange || props.effortPicker))) && (
            <button
              ref={optionsButton} type="button" className="compose-icon options-button"
              aria-label="Chat options" aria-controls={optionsId} aria-expanded={optionsOpen}
              title="Chat options" onClick={() => setOptionsOpen((v) => !v)}
            >
              <SlidersHorizontal className="size-[17px]" aria-hidden />
              <span className="options-label">Options</span>
            </button>
          )}
          <div className="advanced-options" id={optionsId}>
            {props.onModeChange && <ModeSelector mode={mode} onChange={props.onModeChange} keyboard />}
            {props.tools}
          </div>
          <div className="compose-tuning">
            {props.onModelChange && (executorMenu || !!props.models?.length) && (
              <Menu.Root>
                <Menu.Trigger asChild>
                  <button type="button" className="compose-chip model-chip" title={modelLabel} aria-label={props.teamBar ? `Workspace model · Executor · ${modelLabel}` : `Model: ${modelLabel}`}>
                    <span className="truncate">{props.teamBar && "Executor · "}{modelLabel}</span>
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
                              hint={unavailable ? "Unavailable" : selected ? "✓" : undefined}>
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
            {props.effortPicker}
          </div>
          {running && props.onInterrupt && (
            <Tooltip content={<>Stop <Kbd className="ml-1">Esc</Kbd></>}>
              <button
                type="button"
                onClick={props.onInterrupt}
                className="compose-icon stop-button border border-edge text-fg"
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
                  {needsFolder ? "Choose a folder first" : "Send"} <Kbd className="ml-1">⏎</Kbd>
                </>
              )
            }
          >
            <button
              type="button"
              onClick={() => void submit(false)}
              disabled={!canSend || sending}
              data-glass-host={canSend && !sending ? "" : undefined}
              className={clsx(
                "send-button",
                canSend ? "ink-action hover:opacity-90" : "bg-press text-fg-faint",
              )}
              aria-label={running ? "Queue message" : needsFolder && canSend ? "Choose folder before sending" : "Send message"}
              aria-busy={sending || props.changingSettings || false}
            >
              {canSend && !sending && <ButtonGlass tinted pull={false} />}
              {sending || props.changingSettings ? <Spinner className="text-inherit" /> : <ArrowUp className="size-5" strokeWidth={2.35} aria-hidden />}
            </button>
          </Tooltip>
        </div>
      </div>
      {props.changingSettings && <p role="status" className="mt-1 text-center text-xs text-fg-muted">Applying your settings…</p>}
      {error && <p role="alert" className="mt-2 px-2 text-[.825rem] wrap-anywhere text-danger">{error}</p>}
      {mode !== "default" && mode !== "manual" && !disabled && (
        <p className={clsx("compact-access", mode === "bypassPermissions" && "text-danger")} role="status">
          {MODE_LABELS[mode] ?? mode} · {MODE_HELP[mode]}
        </p>
      )}
      {props.home && !disabled && (
        <div className="example-row" role="group" aria-label="Editable examples">
          {!text && !images.length && !sending && !error && EXAMPLES.map(({ icon: Icon, label, text: example }) => (
            <button key={label} type="button" data-glass-host="" className="example tap" onClick={() => {
              if (submitting.current || selected.current.length || ta.current?.value) return;
              setText(example);
              setMenu(null);
              ta.current?.focus();
              requestAnimationFrame(() => ta.current?.setSelectionRange(example.length, example.length));
            }}>
              <ButtonGlass />
              <Icon className="size-4" aria-hidden />
              {label}
            </button>
          ))}
          {(text || images.length > 0) && !error && !sending && (
            <p className="text-center text-[.8rem] text-fg-muted">
              {needsFolder ? "Choose a folder to continue. Your message stays here." : "You can edit your message before sending."}
            </p>
          )}
        </div>
      )}
    </div>
  );
}
