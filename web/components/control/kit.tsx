"use client";

import { restoreDialogFocus } from "@/lib/dialog-focus";

// Control Center building blocks. Built on the app's tokens (globals.css) and primitives
// (components/ui.tsx). Every control has a label, a visible focus state and a disabled state;
// status colours always come with text.

import clsx from "clsx";
import { AlertDialog, RadioGroup, Switch } from "radix-ui";
import { CircleAlert, Lock, Plus, RotateCw, X } from "lucide-react";
import { useId, useRef, useState, type InputHTMLAttributes, type KeyboardEvent, type ReactNode, type SelectHTMLAttributes, type TextareaHTMLAttributes } from "react";
import { OptionGlass, SwitchLens } from "@/components/glass";
import { Button } from "@/components/ui";
import { errorMessage } from "@/lib/toast";

// ---------- page structure ----------

export function PageHeader({ title, description, actions }: { title: string; description?: ReactNode; actions?: ReactNode }) {
  return (
    <div className="mb-7 flex flex-wrap items-start justify-between gap-3">
      <div className="min-w-0">
        <h1 className="text-[clamp(1.8rem,4.5cqi,2.25rem)] leading-tight font-[640] tracking-[-.045em] wrap-anywhere">{title}</h1>
        {description && <p className="mt-2 max-w-2xl text-[.91rem] leading-relaxed wrap-anywhere text-fg-muted">{description}</p>}
      </div>
      {actions && <div className="flex max-w-full flex-wrap items-center gap-2">{actions}</div>}
    </div>
  );
}

/** A titled group of rows on a card. */
export function Section({
  title,
  description,
  actions,
  children,
  className,
  flush,
}: {
  title?: ReactNode;
  description?: ReactNode;
  actions?: ReactNode;
  children: ReactNode;
  className?: string;
  /** No inner padding (for lists that draw their own rows). */
  flush?: boolean;
}) {
  return (
    <section className={clsx("@container/group mb-7", className)}>
      {(title || actions) && (
        <div className="mb-3 flex flex-wrap items-center justify-between gap-2 px-0.5">
          <div className="min-w-0">
            {title && <h2 className="text-[1.065rem] font-semibold tracking-[-.026em] wrap-anywhere">{title}</h2>}
            {description && <p className="mt-1 text-[.835rem] leading-relaxed wrap-anywhere text-fg-muted">{description}</p>}
          </div>
          {actions && <div className="flex max-w-full flex-wrap items-center gap-1.5">{actions}</div>}
        </div>
      )}
      <div className={clsx("glass-pane overflow-hidden rounded-[1.25rem] border border-edge", !flush && "px-4 @lg/group:px-5")}>{children}</div>
    </section>
  );
}

/** A setting: label + help on the left, control on the right (stacked on phones). */
export function Row({
  title,
  description,
  children,
  source,
  htmlFor,
  stack,
}: {
  title: ReactNode;
  description?: ReactNode;
  children?: ReactNode;
  /** Where the current value comes from when it isn't the file being edited. */
  source?: ReactNode;
  htmlFor?: string;
  /** Always put the control below the text (wide controls). */
  stack?: boolean;
}) {
  return (
    <div className={clsx("flex flex-col gap-3 border-b border-line py-4 last:border-0", !stack && "@min-[35rem]/group:flex-row @min-[35rem]/group:items-center @min-[35rem]/group:gap-5")}>
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-center gap-1.5">
          {htmlFor ? (
            <label htmlFor={htmlFor} className="text-sm font-semibold tracking-[-.014em] wrap-anywhere">
              {title}
            </label>
          ) : (
            <p className="text-sm font-semibold tracking-[-.014em] wrap-anywhere">{title}</p>
          )}
          {source}
        </div>
        {description && <div className="mt-1 text-[.835rem] leading-relaxed wrap-anywhere text-fg-muted">{description}</div>}
      </div>
      {children && <div className={clsx("flex min-w-0 max-w-full flex-wrap items-center gap-2", !stack && "@min-[35rem]/group:max-w-[62%] @min-[35rem]/group:shrink-0 @min-[35rem]/group:justify-end")}>{children}</div>}
    </div>
  );
}

/** A list item: status, title, one-line description, meta and actions. */
export function ListRow({
  leading,
  title,
  description,
  meta,
  actions,
  onClick,
  selected,
}: {
  leading?: ReactNode;
  title: ReactNode;
  description?: ReactNode;
  meta?: ReactNode;
  actions?: ReactNode;
  onClick?(): void;
  selected?: boolean;
}) {
  const body = (
    <>
      {leading && <div className="mt-0.5 flex shrink-0 items-center">{leading}</div>}
      <div className="min-w-0 flex-1">
        <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
          <span className="min-w-0 truncate text-sm font-semibold">{title}</span>
          {meta}
        </div>
        {description && <div className="mt-1 line-clamp-2 text-[.815rem] leading-relaxed wrap-anywhere text-fg-muted">{description}</div>}
      </div>
    </>
  );
  return (
    <div className={clsx("flex flex-wrap items-start gap-3 border-b border-edge px-4 py-3.5 last:border-0", selected && "bg-hover")}>
      {onClick ? (
        <button type="button" onClick={onClick} className="-m-1 flex min-w-[min(11rem,100%)] flex-1 items-start gap-3 rounded-lg p-1 text-left outline-none focus-visible:ring-2 focus-visible:ring-accent">
          {body}
        </button>
      ) : (
        <div className="flex min-w-[min(11rem,100%)] flex-1 items-start gap-3">{body}</div>
      )}
      {actions && <div className="flex max-w-full flex-wrap items-center gap-1" onClick={(e) => e.stopPropagation()}>{actions}</div>}
    </div>
  );
}

// ---------- status ----------

type Tone = "neutral" | "ok" | "warn" | "danger" | "accent";

export function Badge({ tone = "neutral", children, title, className }: { tone?: Tone; children: ReactNode; title?: string; className?: string }) {
  return (
    <span
      title={title}
      className={clsx(
        "inline-flex h-5 shrink-0 items-center gap-1 rounded-md px-1.5 text-[11.5px] font-medium leading-none",
        tone === "neutral" && "bg-hover text-fg-muted",
        tone === "ok" && "bg-ok-soft text-ok",
        tone === "warn" && "bg-warn-soft text-warn",
        tone === "danger" && "bg-danger-soft text-danger",
        tone === "accent" && "bg-accent-soft text-accent",
        className,
      )}
    >
      {children}
    </span>
  );
}

/** Dot + text; the text carries the meaning. */
export function StatusText({ tone, children }: { tone: Tone; children: ReactNode }) {
  return (
    <span className="inline-flex items-center gap-1.5 text-[12.5px] text-fg-muted">
      <span
        aria-hidden
        className={clsx(
          "size-2 shrink-0 rounded-full",
          tone === "ok" && "bg-ok",
          tone === "warn" && "bg-warn",
          tone === "danger" && "bg-danger",
          tone === "accent" && "bg-accent",
          tone === "neutral" && "bg-fg-faint",
        )}
      />
      {children}
    </span>
  );
}

const SOURCE_LABELS: Record<string, string> = {
  userSettings: "All projects",
  projectSettings: "Project (shared)",
  localSettings: "Project (only me)",
  policySettings: "Organization",
  flagSettings: "Session",
  cliArg: "Launch option",
  user: "All projects",
  project: "Project (shared)",
  local: "Project (only me)",
  managed: "Organization",
  plugin: "Plugin",
  synced: "ChatGPT",
  dynamic: "Session",
  codexai: "ChatGPT",
};

export function sourceLabel(source: string | null | undefined): string {
  if (!source) return "";
  return SOURCE_LABELS[source] ?? source;
}

/** "from All projects" / "Organization 🔒" — shown when a value comes from elsewhere. */
export function SourceChip({ source, prefix = "from", plugin }: { source: string | null | undefined; prefix?: string; plugin?: string | null }) {
  if (!source) return null;
  const locked = source === "policySettings" || source === "managed";
  const label = plugin ? `plugin ${plugin.split("@")[0]}` : sourceLabel(source);
  return (
    <Badge tone={locked ? "warn" : "neutral"} title={locked ? "Set by your organization; it can't be changed here." : undefined}>
      {locked && <Lock className="size-3" aria-hidden />}
      {prefix ? `${prefix} ${label}` : label}
    </Badge>
  );
}

/** Usage bar with an accessible value. */
export function Meter({ value, label, detail }: { value: number | null | undefined; label: string; detail?: ReactNode }) {
  const pct = Math.max(0, Math.min(100, value ?? 0));
  const tone = pct >= 90 ? "bg-danger" : pct >= 70 ? "bg-warn" : "bg-accent";
  return (
    <div>
      <div className="mb-1.5 flex items-baseline justify-between gap-3 text-[13px]">
        <span className="font-medium">{label}</span>
        <span className="tabular-nums text-fg-muted">{value == null ? "—" : `${Math.round(pct)}% used`}</span>
      </div>
      <div role="meter" aria-label={label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={value ?? undefined} className="h-2 overflow-hidden rounded-full bg-press">
        <div className={clsx("h-full rounded-full transition-[width] duration-500", tone)} style={{ width: `${pct}%` }} />
      </div>
      {detail && <div className="mt-1 text-[12px] text-fg-faint">{detail}</div>}
    </div>
  );
}

// ---------- inputs ----------

// The 38 px knob moves between 2 px and 24 px on the 64 px track.
const travel = 22;
type SwitchPress = { id: number; start: number; initial: boolean; position: number; moved: boolean; cancelled: boolean };

export function Toggle({
  checked,
  onChange,
  label,
  disabled,
  id,
}: {
  checked: boolean;
  onChange(checked: boolean): void;
  label: string;
  disabled?: boolean;
  id?: string;
}) {
  const [press, setPress] = useState<SwitchPress | null>(null);
  const pending = useRef<{ initial: boolean; next: boolean | null } | null>(null);
  // Polls may disable and re-enable a switch, or change its value, within one
  // press. The old gesture must stay cancelled even if the original state returns.
  if (press && !press.cancelled && (disabled || press.initial !== checked)) {
    setPress({ ...press, cancelled: true });
  }
  const cancel = (id: number) => {
    if (press?.id === id) setPress(null);
  };

  return (
    <Switch.Root
      id={id}
      checked={checked}
      onCheckedChange={onChange}
      disabled={disabled}
      aria-label={label}
      className="switch-track"
      onPointerDown={(e) => {
        if (disabled || e.button !== 0 || !e.isPrimary) return;
        pending.current = null;
        setPress({ id: e.pointerId, start: e.clientX, initial: checked, position: Number(checked), moved: false, cancelled: false });
      }}
      onPointerMove={(e) => {
        if (!press || press.id !== e.pointerId || press.cancelled || disabled) return;
        const dx = e.clientX - press.start;
        if (!press.moved && Math.abs(dx) < 3) return;
        if (!press.moved && e.buttons) e.currentTarget.setPointerCapture(e.pointerId);
        const position = Math.max(0, Math.min(1, Number(press.initial) + dx / travel));
        setPress({ ...press, moved: true, position });
      }}
      onPointerUp={(e) => {
        if (press?.id !== e.pointerId) return;
        const box = e.currentTarget.getBoundingClientRect();
        const cancelled = press.cancelled || disabled || e.clientY < box.top || e.clientY > box.bottom;
        if (press.moved || cancelled) {
          const next = Number(press.initial) + (e.clientX - press.start) / travel > .5;
          pending.current = { initial: press.initial, next: cancelled ? null : next };
        }
        setPress(null);
      }}
      onPointerLeave={(e) => { if (!e.currentTarget.hasPointerCapture(e.pointerId)) cancel(e.pointerId); }}
      onPointerCancel={(e) => cancel(e.pointerId)}
      onLostPointerCapture={(e) => cancel(e.pointerId)}
      onClick={(e) => {
        const action = pending.current;
        pending.current = null;
        // Radix handles taps, Space and external labels. A drag chooses a side
        // instead of toggling a second time. Only a committed change moves the knob.
        if (!action || !e.detail) return;
        e.preventDefault();
        if (!disabled && action.initial === checked && action.next !== null && checked !== action.next) onChange(action.next);
      }}
    >
      <SwitchLens checked={checked} preview={press && !press.cancelled ? press.position : null} />
      <span aria-hidden="true" className="switch-base">
        <Switch.Thumb className="switch-knob" />
      </span>
    </Switch.Root>
  );
}

export function Segmented<T extends string>({
  value,
  options,
  onChange,
  label,
  disabled,
  lens = false,
}: {
  value: T | null | undefined;
  options: readonly { value: NoInfer<T>; label: ReactNode; title?: string }[];
  onChange(value: NoInfer<T>): void;
  label: string;
  disabled?: boolean;
  /** Enable the kit’s movable lens only for static, non-user-supplied labels. */
  lens?: boolean;
}) {
  const group = useRef<HTMLDivElement>(null);
  const interactive = lens && !disabled;

  // Radix defers arrow focus to a timer but selects only while the key is
  // held. A quick keyup can otherwise leave focus and selection on different items.
  function move(event: KeyboardEvent<HTMLButtonElement>) {
    if (disabled || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey || event.nativeEvent.isComposing) return;
    const horizontal = event.key === "ArrowLeft" || event.key === "ArrowRight";
    if (!horizontal && event.key !== "ArrowUp" && event.key !== "ArrowDown") return;
    const items = Array.from(group.current?.querySelectorAll<HTMLButtonElement>('[role="radio"]:enabled') ?? []);
    const index = items.indexOf(event.currentTarget);
    if (index < 0) return;
    event.preventDefault();
    event.stopPropagation();
    const forward = event.key === "ArrowDown" || event.key === "ArrowRight";
    const rtl = horizontal && getComputedStyle(event.currentTarget).direction === "rtl";
    const next = items[(index + (forward !== rtl ? 1 : -1) + items.length) % items.length];
    next?.focus();
    next?.click();
  }

  return (
    <RadioGroup.Root
      ref={group}
      data-glass-host={interactive ? "" : undefined}
      aria-label={label}
      className="segments"
      value={value ?? null}
      disabled={disabled}
      onValueChange={(next) => {
        const chosen = options.find((option) => option.value === next);
        if (!chosen) return;
        const root = group.current;
        // A lens drag dispatches a synthetic click. Keep subsequent keyboard input on its destination.
        if (interactive && root?.contains(document.activeElement)) {
          const radios = Array.from(root.querySelectorAll<HTMLButtonElement>('[role="radio"]'));
          radios.find((radio) => radio.value === next)?.focus({ preventScroll: true });
        }
        onChange(chosen.value);
      }}
    >
      {interactive && <OptionGlass group={group} value={value ?? null} />}
      {options.map((o) => (
        <RadioGroup.Item key={o.value} value={o.value} title={o.title} className="segment" onKeyDown={move}>
          {o.value === value && <span className="segment-lens" data-glass-highlight="" aria-hidden="true" />}
          <span className="segment-title">{o.label}</span>
        </RadioGroup.Item>
      ))}
    </RadioGroup.Root>
  );
}

const fieldClass =
  "min-h-10 w-full min-w-0 rounded-control border border-edge-strong bg-surface px-3 text-[.86rem] text-fg outline-none transition-[border,box-shadow] placeholder:text-fg-faint focus:border-accent focus:ring-2 focus:ring-accent-soft disabled:opacity-60 pointer-coarse:min-h-11 pointer-coarse:text-base";

export function TextInput({ className, invalid, ...rest }: InputHTMLAttributes<HTMLInputElement> & { invalid?: boolean }) {
  return <input {...rest} aria-invalid={invalid || undefined} className={clsx(fieldClass, invalid && "border-danger", className)} />;
}

export function TextArea({ className, ...rest }: TextareaHTMLAttributes<HTMLTextAreaElement>) {
  return <textarea {...rest} className={clsx(fieldClass, "h-auto min-h-[88px] py-2 leading-relaxed", className)} />;
}

export function Select({ className, children, ...rest }: SelectHTMLAttributes<HTMLSelectElement>) {
  return (
    <select {...rest} className={clsx(fieldClass, "cursor-pointer appearance-none bg-[length:16px] bg-[right_8px_center] bg-no-repeat pr-8", className)} style={{ backgroundImage: CHEVRON }}>
      {children}
    </select>
  );
}
const CHEVRON = `url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24' fill='none' stroke='%237a8191' stroke-width='2' stroke-linecap='round' stroke-linejoin='round'%3E%3Cpath d='m6 9 6 6 6-6'/%3E%3C/svg%3E")`;

/** Labelled field for forms (dialogs, editors). */
export function Field({ label, hint, error, children, htmlFor }: { label: ReactNode; hint?: ReactNode; error?: string | null; children: ReactNode; htmlFor?: string }) {
  return (
    <div className="mb-3.5">
      <label htmlFor={htmlFor} className="mb-1.5 block text-[12.5px] font-medium text-fg">
        {label}
      </label>
      {children}
      {error ? (
        <p role="alert" className="mt-1 text-[12px] text-danger">
          {error}
        </p>
      ) : (
        hint && <p className="mt-1 text-[12px] leading-relaxed text-fg-faint">{hint}</p>
      )}
    </div>
  );
}

/** A list of short strings (tools, globs, folders). Enter or comma adds. */
export function TagInput({
  values,
  onChange,
  placeholder,
  suggestions,
  label,
  mono,
}: {
  values: string[];
  onChange(values: string[]): void;
  placeholder?: string;
  suggestions?: string[];
  label: string;
  mono?: boolean;
}) {
  const [draft, setDraft] = useState("");
  const listId = useId();
  const add = (raw: string) => {
    const parts = raw
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean)
      .filter((s) => !values.includes(s));
    if (parts.length) onChange([...values, ...parts]);
    setDraft("");
  };
  return (
    <div className="flex min-h-9 w-full flex-wrap items-center gap-1 rounded-control border border-edge bg-surface px-1.5 py-1 focus-within:border-accent focus-within:ring-2 focus-within:ring-accent-soft">
      {values.map((v) => (
        <span key={v} className={clsx("inline-flex h-6 max-w-full items-center gap-1 rounded-md bg-hover pl-2 pr-1 text-[12.5px]", mono && "font-mono text-[12px]")}>
          <span className="truncate">{v}</span>
          <button type="button" aria-label={`Remove ${v}`} onClick={() => onChange(values.filter((x) => x !== v))} className="rounded p-0.5 text-fg-faint hover:text-fg">
            <X className="size-3" />
          </button>
        </span>
      ))}
      <input
        aria-label={label}
        list={suggestions?.length ? listId : undefined}
        value={draft}
        placeholder={values.length ? "" : placeholder}
        onChange={(e) => (e.target.value.endsWith(",") ? add(e.target.value) : setDraft(e.target.value))}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            add(draft);
          } else if (e.key === "Backspace" && !draft && values.length) {
            onChange(values.slice(0, -1));
          }
        }}
        onBlur={() => draft && add(draft)}
        className={clsx("h-6 min-w-[120px] flex-1 bg-transparent px-1 text-[13px] outline-none placeholder:text-fg-faint", mono && "font-mono text-[12.5px]")}
      />
      {suggestions?.length ? (
        <datalist id={listId}>
          {suggestions.map((s) => (
            <option key={s} value={s} />
          ))}
        </datalist>
      ) : null}
    </div>
  );
}

export interface KeyValue {
  key: string;
  value: string;
  /** Identity is independent of a user-editable key or list position. */
  originalKey?: string;
  rowId?: string;
  masked?: boolean;
}

interface KeyValueProps {
  entries: KeyValue[];
  onChange(entries: KeyValue[]): void;
  keyPlaceholder?: string;
  valuePlaceholder?: string;
  onReveal?(key: string, entry: KeyValue): Promise<string | null>;
  addLabel?: string;
}

function KeyValueRow({ entry, update, remove, keyPlaceholder = "NAME", valuePlaceholder = "value", onReveal }:
  Pick<KeyValueProps, "keyPlaceholder" | "valuePlaceholder" | "onReveal"> & {
    entry: KeyValue;
    update(patch: Partial<KeyValue>): void;
    remove(): void;
  }) {
  // Revealing is a view operation. A delayed result belongs to this
  // exact immutable row only, and can never replace the editable array.
  const [result, setResult] = useState<{ entry: KeyValue; value?: string; loading?: boolean; error?: string } | null>(null);
  const reveal = result?.entry === entry ? result : null;
  const masked = entry.masked && reveal?.value === undefined;
  const show = async () => {
    if (!onReveal) return;
    setResult({ entry, loading: true });
    try {
      const value = await onReveal(entry.originalKey ?? entry.key, entry);
      setResult((prior) => prior?.entry === entry ? { entry, value: value ?? undefined } : prior);
    } catch (error) {
      setResult((prior) => prior?.entry === entry ? { entry, error: errorMessage(error) } : prior);
    }
  };
  return (
    <>
      <div className="flex items-center gap-1.5">
        <TextInput aria-label="Name" value={entry.key} placeholder={keyPlaceholder} onChange={(ev) => update({
          key: ev.target.value, ...(reveal?.value !== undefined ? { value: reveal.value, masked: false } : {}),
        })} className="w-[40%] font-mono text-[12.5px]" />
        <TextInput
          aria-label={`Value of ${entry.key || "variable"}`}
          value={masked ? "" : reveal?.value ?? entry.value}
          placeholder={masked ? "•••••• (unchanged)" : valuePlaceholder}
          onChange={(ev) => update({ value: ev.target.value, masked: false })}
          className="flex-1 font-mono text-[12.5px]"
        />
        {masked && onReveal && <Button size="sm" variant="ghost" loading={reveal?.loading} onClick={show}>Show</Button>}
        <button type="button" aria-label={`Remove ${entry.key || "row"}`} onClick={remove} className="rounded-md p-1.5 text-fg-faint hover:bg-hover hover:text-fg">
          <X className="size-3.5" />
        </button>
      </div>
      {reveal?.error && <p role="alert" className="text-xs text-danger">{reveal.error}</p>}
    </>
  );
}

/** Environment variables and headers. */
export function KeyValueEditor({ entries, onChange, keyPlaceholder, valuePlaceholder, onReveal, addLabel = "Add variable" }: KeyValueProps) {
  return (
    <div className="space-y-1.5">
      {entries.map((entry, i) => (
        <KeyValueRow key={entry.rowId ?? JSON.stringify(["original", entry.originalKey ?? i])}
          entry={entry} keyPlaceholder={keyPlaceholder} valuePlaceholder={valuePlaceholder} onReveal={onReveal}
          update={(patch) => onChange(entries.map((row) => row === entry ? { ...entry, ...patch } : row))}
          remove={() => onChange(entries.filter((row) => row !== entry))}
        />
      ))}
      <Button size="sm" variant="ghost" onClick={() => onChange([...entries, { key: "", value: "", rowId: crypto.randomUUID() }])}>
        <Plus className="size-3.5" aria-hidden /> {addLabel}
      </Button>
    </div>
  );
}

// ---------- feedback ----------

export function Skeleton({ className }: { className?: string }) {
  return <div aria-hidden className={clsx("skeleton h-4", className)} />;
}

/** Placeholder rows while a list loads. */
export function SkeletonRows({ rows = 3 }: { rows?: number }) {
  return (
    <div aria-busy="true" aria-label="Loading">
      {Array.from({ length: rows }, (_, i) => (
        <div key={i} className="flex items-center gap-3 border-b border-edge px-4 py-3.5 last:border-0">
          <Skeleton className="size-2.5 rounded-full" />
          <div className="flex-1 space-y-1.5">
            <Skeleton className="h-3.5 w-1/3" />
            <Skeleton className="h-3 w-2/3" />
          </div>
        </div>
      ))}
    </div>
  );
}

export function ErrorBox({ error, retry, title = "Couldn't load this" }: { error: unknown; retry?(): void; title?: string }) {
  return (
    <div role="alert" className="flex items-start gap-3 rounded-well border border-danger/25 bg-danger-soft px-4 py-3">
      <CircleAlert className="mt-0.5 size-4 shrink-0 text-danger" aria-hidden />
      <div className="min-w-0 flex-1">
        <p className="text-[13px] font-medium">{title}</p>
        <p className="mt-0.5 break-words text-[12.5px] text-fg-muted">{errorMessage(error)}</p>
      </div>
      {retry && (
        <Button size="sm" variant="ghost" onClick={retry}>
          <RotateCw className="size-3.5" aria-hidden /> Retry
        </Button>
      )}
    </div>
  );
}

export function Notice({ tone = "neutral", children, icon }: { tone?: "neutral" | "warn" | "accent"; children: ReactNode; icon?: ReactNode }) {
  return (
    <div
      className={clsx(
        "mb-4 flex items-start gap-2.5 rounded-well px-3.5 py-2.5 text-[12.5px] leading-relaxed",
        tone === "neutral" && "bg-hover text-fg-muted",
        tone === "warn" && "bg-warn-soft text-fg",
        tone === "accent" && "bg-accent-soft text-fg",
      )}
    >
      {icon && <span className="mt-0.5 shrink-0 [&>svg]:size-4">{icon}</span>}
      <div className="min-w-0 flex-1">{children}</div>
    </div>
  );
}

/** "Are you sure?" with a clear consequence and a named destructive action. */
export function ConfirmDialog({
  open,
  onOpenChange,
  title,
  description,
  confirmLabel,
  onConfirm,
  danger,
}: {
  open: boolean;
  onOpenChange(open: boolean): void;
  title: string;
  description: ReactNode;
  confirmLabel: string;
  onConfirm(): Promise<void> | void;
  danger?: boolean;
}) {
  const [busy, setBusy] = useState(false);
  return (
    <AlertDialog.Root open={open} onOpenChange={onOpenChange}>
      <AlertDialog.Portal>
        <AlertDialog.Overlay className="fixed inset-0 z-40 bg-(--scrim)" />
        <AlertDialog.Content onCloseAutoFocus={restoreDialogFocus} className="glass-float glass-sheet fixed left-1/2 top-(--dialog-top) z-50 max-h-(--dialog-max-h) w-[calc(100vw-24px)] max-w-md -translate-x-1/2 overflow-y-auto rounded-pane border border-edge p-5 outline-none animate-in">
          <AlertDialog.Title className="text-[1.1rem] font-semibold tracking-[-.025em] wrap-anywhere">{title}</AlertDialog.Title>
          <AlertDialog.Description asChild>
            <div className="mt-1.5 text-[13px] leading-relaxed text-fg-muted">{description}</div>
          </AlertDialog.Description>
          <div className="mt-5 flex flex-wrap justify-end gap-2">
            <AlertDialog.Cancel asChild>
              <Button variant="ghost">Cancel</Button>
            </AlertDialog.Cancel>
            <Button
              variant={danger ? "danger" : "primary"}
              loading={busy}
              onClick={async () => {
                setBusy(true);
                try {
                  await onConfirm();
                  onOpenChange(false);
                } finally {
                  setBusy(false);
                }
              }}
            >
              {confirmLabel}
            </Button>
          </div>
        </AlertDialog.Content>
      </AlertDialog.Portal>
    </AlertDialog.Root>
  );
}
