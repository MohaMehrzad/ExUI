"use client";

// Control Center building blocks. Built on the app's tokens (globals.css) and primitives
// (components/ui.tsx). Every control has a label, a visible focus state and a disabled state;
// status colours always come with text.

import clsx from "clsx";
import { AlertDialog, Switch } from "radix-ui";
import { CircleAlert, Lock, Plus, RotateCw, X } from "lucide-react";
import { useId, useState, type InputHTMLAttributes, type ReactNode, type SelectHTMLAttributes, type TextareaHTMLAttributes } from "react";
import { Button } from "@/components/ui";
import { errorMessage } from "@/lib/toast";

// ---------- page structure ----------

export function PageHeader({ title, description, actions }: { title: string; description?: ReactNode; actions?: ReactNode }) {
  return (
    <div className="mb-6 flex flex-col gap-3 sm:flex-row sm:items-start sm:justify-between">
      <div className="min-w-0">
        <h1 className="text-[24px] font-semibold tracking-[-0.015em]">{title}</h1>
        {description && <p className="mt-1 max-w-2xl text-[13.5px] leading-relaxed text-fg-muted">{description}</p>}
      </div>
      {actions && <div className="flex shrink-0 flex-wrap items-center gap-2">{actions}</div>}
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
    <section className={clsx("mb-6", className)}>
      {(title || actions) && (
        <div className="mb-2 flex items-end justify-between gap-3 px-1">
          <div className="min-w-0">
            {title && <h2 className="text-[13px] font-semibold">{title}</h2>}
            {description && <p className="mt-0.5 text-[12.5px] leading-relaxed text-fg-muted">{description}</p>}
          </div>
          {actions && <div className="flex shrink-0 items-center gap-1.5">{actions}</div>}
        </div>
      )}
      <div className={clsx("glass-pane overflow-hidden rounded-well border border-edge", !flush && "px-4")}>{children}</div>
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
    <div className={clsx("flex flex-col gap-2.5 border-b border-line py-3.5 last:border-0", !stack && "sm:flex-row sm:items-center sm:gap-6")}>
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-center gap-1.5">
          {htmlFor ? (
            <label htmlFor={htmlFor} className="text-[13.5px] font-medium">
              {title}
            </label>
          ) : (
            <p className="text-[13.5px] font-medium">{title}</p>
          )}
          {source}
        </div>
        {description && <div className="mt-0.5 text-[12.5px] leading-relaxed text-fg-muted">{description}</div>}
      </div>
      {children && <div className={clsx("flex min-w-0 items-center gap-2", !stack && "sm:shrink-0 sm:justify-end")}>{children}</div>}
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
          <span className="min-w-0 truncate text-[13.5px] font-medium">{title}</span>
          {meta}
        </div>
        {description && <div className="mt-0.5 line-clamp-2 text-[12.5px] leading-relaxed text-fg-muted">{description}</div>}
      </div>
    </>
  );
  return (
    <div className={clsx("flex items-start gap-3 border-b border-edge px-4 py-3 last:border-0", selected && "bg-hover")}>
      {onClick ? (
        <button type="button" onClick={onClick} className="-m-1 flex min-w-0 flex-1 items-start gap-3 rounded-lg p-1 text-left outline-none focus-visible:ring-2 focus-visible:ring-accent">
          {body}
        </button>
      ) : (
        <div className="flex min-w-0 flex-1 items-start gap-3">{body}</div>
      )}
      {actions && <div className="flex shrink-0 items-center gap-1" onClick={(e) => e.stopPropagation()}>{actions}</div>}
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
  return (
    <Switch.Root
      id={id}
      checked={checked}
      onCheckedChange={onChange}
      disabled={disabled}
      aria-label={label}
      className={clsx(
        "relative inline-flex h-[22px] w-[38px] shrink-0 items-center rounded-full border border-transparent transition-colors duration-150",
        "outline-none focus-visible:ring-2 focus-visible:ring-accent focus-visible:ring-offset-2 focus-visible:ring-offset-field disabled:opacity-50",
        checked ? "bg-accent" : "bg-edge-strong",
      )}
    >
      <Switch.Thumb className="block size-[18px] translate-x-[1px] rounded-full bg-white shadow-sm transition-transform duration-150 data-[state=checked]:translate-x-[17px]" />
    </Switch.Root>
  );
}

export function Segmented<T extends string>({
  value,
  options,
  onChange,
  label,
  disabled,
}: {
  value: T | null | undefined;
  options: readonly { value: NoInfer<T>; label: ReactNode; title?: string }[];
  onChange(value: NoInfer<T>): void;
  label: string;
  disabled?: boolean;
}) {
  return (
    <div role="radiogroup" aria-label={label} className="inline-flex max-w-full flex-wrap rounded-control border border-edge bg-hover p-0.5">
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          role="radio"
          aria-checked={value === o.value}
          title={o.title}
          disabled={disabled}
          onClick={() => onChange(o.value)}
          className={clsx(
            "flex h-7 items-center gap-1.5 rounded-md px-2.5 text-[13px] outline-none transition-colors focus-visible:ring-2 focus-visible:ring-accent disabled:opacity-50 pointer-coarse:h-9",
            value === o.value ? "glass-raised font-medium text-fg" : "text-fg-muted hover:text-fg",
          )}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}

const fieldClass =
  "h-9 w-full min-w-0 rounded-control border border-edge bg-surface px-3 text-[13.5px] text-fg outline-none transition-[border,box-shadow] placeholder:text-fg-faint focus:border-accent focus:ring-2 focus:ring-accent-soft disabled:opacity-60";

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
  /** Value is masked and unchanged unless retyped. */
  masked?: boolean;
}

/** Environment variables / headers. Masked values show dots until revealed or retyped. */
export function KeyValueEditor({
  entries,
  onChange,
  keyPlaceholder = "NAME",
  valuePlaceholder = "value",
  onReveal,
  addLabel = "Add variable",
}: {
  entries: KeyValue[];
  onChange(entries: KeyValue[]): void;
  keyPlaceholder?: string;
  valuePlaceholder?: string;
  onReveal?(key: string): Promise<string | null>;
  addLabel?: string;
}) {
  const update = (i: number, patch: Partial<KeyValue>) => onChange(entries.map((e, j) => (j === i ? { ...e, ...patch } : e)));
  return (
    <div className="space-y-1.5">
      {entries.map((e, i) => (
        <div key={i} className="flex items-center gap-1.5">
          <TextInput aria-label="Name" value={e.key} placeholder={keyPlaceholder} onChange={(ev) => update(i, { key: ev.target.value })} className="w-[40%] font-mono text-[12.5px]" />
          <TextInput
            aria-label={`Value of ${e.key || "variable"}`}
            value={e.masked ? "" : e.value}
            placeholder={e.masked ? "•••••• (unchanged)" : valuePlaceholder}
            onChange={(ev) => update(i, { value: ev.target.value, masked: false })}
            className="flex-1 font-mono text-[12.5px]"
          />
          {e.masked && onReveal && (
            <Button
              size="sm"
              variant="ghost"
              onClick={async () => {
                const v = await onReveal(e.key);
                if (v !== null) update(i, { value: v, masked: false });
              }}
            >
              Show
            </Button>
          )}
          <button type="button" aria-label={`Remove ${e.key || "row"}`} onClick={() => onChange(entries.filter((_, j) => j !== i))} className="rounded-md p-1.5 text-fg-faint hover:bg-hover hover:text-fg">
            <X className="size-3.5" />
          </button>
        </div>
      ))}
      <Button size="sm" variant="ghost" onClick={() => onChange([...entries, { key: "", value: "" }])}>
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
        <AlertDialog.Content className="glass-float fixed left-1/2 top-(--dialog-top) z-50 max-h-(--dialog-max-h) w-[calc(100vw-24px)] max-w-md -translate-x-1/2 overflow-y-auto rounded-pane border border-edge p-5 outline-none animate-in">
          <AlertDialog.Title className="text-[15px] font-semibold tracking-[-0.005em]">{title}</AlertDialog.Title>
          <AlertDialog.Description asChild>
            <div className="mt-1.5 text-[13px] leading-relaxed text-fg-muted">{description}</div>
          </AlertDialog.Description>
          <div className="mt-5 flex justify-end gap-2">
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
