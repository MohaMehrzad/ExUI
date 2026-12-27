"use client";

import { rememberOpener, restoreDialogFocus } from "@/lib/dialog-focus";

// Small, consistent primitives. Every interactive element has a visible focus state, a label,
// and a pressed/disabled state.

import clsx from "clsx";
import { Dialog as RDialog, DropdownMenu, Tooltip as RTooltip } from "radix-ui";
import { Check, Loader2, X } from "lucide-react";
import { forwardRef, type ButtonHTMLAttributes, type ReactNode } from "react";
import { ButtonGlass, PopupGlass } from "@/components/glass";
import type { RunState } from "@/lib/types";

type Variant = "primary" | "secondary" | "ghost" | "danger";
type Size = "sm" | "md";

export const Button = forwardRef<
  HTMLButtonElement,
  ButtonHTMLAttributes<HTMLButtonElement> & { variant?: Variant; size?: Size; loading?: boolean }
>(function Button({ variant = "secondary", size = "md", loading, className, children, disabled, ...rest }, ref) {
  const glass = variant !== "ghost" && size === "md" && !disabled && !loading;
  return (
    <button
      ref={ref}
      data-glass-host={glass ? "" : undefined}
      data-size={size}
      data-variant={variant}
      aria-busy={loading || undefined}
      disabled={disabled || loading}
      className={clsx(
        "action inline-flex select-none items-center justify-center gap-1.5 font-semibold disabled:opacity-50",
        size === "sm" ? "text-[.8125rem]" : "text-sm",
        // Primary is ink on the field: the one solid, high-contrast action in view.
        variant === "primary" && "bg-fg text-field hover:opacity-90 active:opacity-80",
        variant === "secondary" && "glass-raised border border-edge text-fg hover:bg-float active:bg-press",
        variant === "ghost" && "text-fg-muted hover:bg-hover hover:text-fg active:bg-press",
        // accent-fg is the ink that reads on saturated colours (white in light, near-black in dark).
        variant === "danger" && "bg-danger text-accent-fg hover:opacity-90 active:opacity-80",
        className,
      )}
      {...rest}
    >
      {glass && <ButtonGlass tinted={variant !== "secondary"} pull={false} />}
      {loading && <Loader2 className="size-3.5 animate-spin" aria-hidden />}
      {children}
    </button>
  );
});

export const IconButton = forwardRef<
  HTMLButtonElement,
  ButtonHTMLAttributes<HTMLButtonElement> & { label: string; size?: "sm" | "md"; active?: boolean }
>(function IconButton({ label, size = "md", active, className, children, ...rest }, ref) {
  return (
    <button
      ref={ref}
      aria-label={label}
      title={label}
      className={clsx(
        "tap icon-button inline-flex shrink-0 items-center justify-center rounded-full text-fg-muted hover:bg-hover hover:text-fg active:bg-press disabled:opacity-40",
        // Bigger targets for fingers.
        size === "sm" ? "size-8" : "size-9",
        active && "bg-hover text-fg",
        className,
      )}
      {...rest}
    >
      {children}
    </button>
  );
});

export function Kbd({ children, className }: { children: ReactNode; className?: string }) {
  return (
    <kbd className={clsx("inline-flex h-5 min-w-5 items-center justify-center rounded-[5px] border border-edge bg-hover px-1 font-sans text-[11px] text-fg-muted", className)}>
      {children}
    </kbd>
  );
}

export function Spinner({ className, label = "Loading" }: { className?: string; label?: string }) {
  return <Loader2 className={clsx("size-4 animate-spin text-fg-faint", className)} aria-label={label} />;
}

/** Status dot; colour is never the only signal (pair with text or an aria-label). */
export function StatusDot({ state, className }: { state: RunState | "offline" | null | undefined; className?: string }) {
  const color =
    state === "awaiting_input"
      ? "bg-warn"
      : state === "running" || state === "starting"
        ? "bg-working animate-pulse-dot"
        : state === "idle" || state === "stopping"
          ? "bg-ok"
          : "bg-transparent";
  const label =
    state === "awaiting_input" ? "Needs your input" : state === "running" ? "Working" : state === "starting" ? "Starting" : state === "idle" ? "Live" : "";
  if (!label) return null;
  return <span role="img" aria-label={label} title={label} className={clsx("inline-block size-2 shrink-0 rounded-full", color, className)} />;
}

export function Tooltip({ content, children, side = "top" }: { content: ReactNode; children: ReactNode; side?: "top" | "bottom" | "left" | "right" }) {
  return (
    <RTooltip.Root delayDuration={350}>
      <RTooltip.Trigger asChild>{children}</RTooltip.Trigger>
      <RTooltip.Portal>
        <RTooltip.Content side={side} sideOffset={6} collisionPadding={8} className="z-50 max-w-[min(21rem,calc(100vw-1rem))] rounded-xl bg-fg px-3 py-1.5 text-xs wrap-anywhere text-field shadow-float">
          {content}
        </RTooltip.Content>
      </RTooltip.Portal>
    </RTooltip.Root>
  );
}

export function Dialog({
  open,
  onOpenChange,
  title,
  description,
  children,
  footer,
  className,
  hideClose,
  nested,
  size = "auto",
}: {
  open: boolean;
  onOpenChange(open: boolean): void;
  title: ReactNode;
  description?: ReactNode;
  children: ReactNode;
  footer?: ReactNode;
  className?: string;
  hideClose?: boolean;
  /** Place both the scrim and the content above an existing dialog. */
  nested?: boolean;
  /** auto: as tall as its content (scrolls past the screen). fill: the screen's height, for a
   *  terminal or editor whose child takes the rest (`min-h-0 flex-1`). */
  size?: "auto" | "fill";
}) {
  return (
    <RDialog.Root open={open} onOpenChange={onOpenChange}>
      <RDialog.Portal>
        {/* A plain scrim: blurring the whole page would cost a full-screen repaint for little. */}
        <RDialog.Overlay className={clsx("fixed inset-0 bg-(--scrim) data-[state=open]:animate-in", nested ? "z-[55]" : "z-40")} />
        <RDialog.Content onCloseAutoFocus={restoreDialogFocus}
          className={clsx(
            "glass-float glass-sheet fixed left-1/2 flex w-[calc(100vw-24px)] max-w-lg -translate-x-1/2 flex-col rounded-pane border border-edge outline-none animate-in",
            nested ? "z-[56]" : "z-50",
            footer && "dialog-with-actions",
            size === "fill" ? "top-(--dialog-inset) h-(--dialog-fill-h)" : "top-(--dialog-top) max-h-(--dialog-max-h)",
            className,
          )}
        >
          {size === "auto" && <PopupGlass />}
          <div className="flex shrink-0 items-start justify-between gap-3 px-5 pb-3 pt-5 short:py-2.5">
            <div className="min-w-0">
              <RDialog.Title className="text-[1.125rem] font-semibold tracking-[-0.032em] wrap-anywhere">{title}</RDialog.Title>
              {description ? (
                <RDialog.Description className="mt-1 text-[.84rem] leading-relaxed wrap-anywhere text-fg-muted">{description}</RDialog.Description>
              ) : (
                <RDialog.Description className="sr-only">{typeof title === "string" ? title : "Dialog"}</RDialog.Description>
              )}
            </div>
            {!hideClose && (
              <RDialog.Close asChild>
                <IconButton label="Close" size="sm" className="-mr-1.5 -mt-0.5">
                  <X className="size-4" />
                </IconButton>
              </RDialog.Close>
            )}
          </div>
          <div className={clsx("dialog-body min-h-0 flex-1 px-5 pb-5", size === "fill" ? "flex flex-col" : "overflow-y-auto")}>{children}</div>
          {footer && <div className="shrink-0 border-t border-edge px-5 py-3.5">{footer}</div>}
        </RDialog.Content>
      </RDialog.Portal>
    </RDialog.Root>
  );
}

// Radix moves a modal menu into a portal and marks its background aria-hidden.
// Match that boundary for keyboard navigation until the portal unmounts.
function isolateMenu(menu: HTMLDivElement | null) {
  if (!menu) return;
  // Pointer activation opens a Radix menu without necessarily focusing the
  // trigger. Remember it in case one of the items opens a dialog.
  const trigger = document.getElementById(menu.getAttribute("aria-labelledby") ?? "");
  if (trigger) rememberOpener(trigger);
  const background: HTMLElement[] = [];
  const frame = requestAnimationFrame(() => {
    if (!menu.isConnected) return;
    for (const el of document.querySelectorAll<HTMLElement>('[data-aria-hidden="true"][aria-hidden="true"]:not([inert])')) {
      if (el.contains(menu) || el.hasAttribute("data-radix-focus-guard")) continue;
      el.inert = true;
      background.push(el);
    }
  });
  return () => {
    cancelAnimationFrame(frame);
    for (const el of background) el.inert = false;
  };
}

export const Menu = {
  Root: DropdownMenu.Root,
  Trigger: DropdownMenu.Trigger,
  Content({ children, align = "end", className }: { children: ReactNode; align?: "start" | "end" | "center"; className?: string }) {
    return (
      <DropdownMenu.Portal>
        <DropdownMenu.Content
          ref={isolateMenu}
          onCloseAutoFocus={(event) => {
            // Radix schedules this after unmount. Don't steal focus from a new
            // dialog or a field the user has already returned to.
            if (document.activeElement && document.activeElement !== document.body) event.preventDefault();
          }}
          align={align}
          sideOffset={7}
          collisionPadding={8}
          className={clsx("glass-float relative isolate z-50 max-h-(--radix-dropdown-menu-content-available-height) min-w-48 max-w-(--radix-dropdown-menu-content-available-width) overflow-y-auto overscroll-contain rounded-well border border-edge p-1.5 text-[.84rem] outline-none animate-in", className)}
        >
          <PopupGlass />
          {children}
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    );
  },
  Item({
    children,
    onSelect,
    danger,
    disabled,
    icon,
    hint,
  }: {
    children: ReactNode;
    onSelect?(): void;
    danger?: boolean;
    disabled?: boolean;
    icon?: ReactNode;
    hint?: ReactNode;
  }) {
    return (
      <DropdownMenu.Item
        disabled={disabled}
        onSelect={onSelect}
        className={clsx(
          "flex min-h-9 cursor-pointer select-none items-center gap-2.5 rounded-control px-2.5 py-1.5 outline-none pointer-coarse:min-h-11 data-[disabled]:opacity-40 data-[highlighted]:bg-hover",
          danger ? "text-danger" : "text-fg",
        )}
      >
        {icon && <span className="flex size-4 shrink-0 items-center justify-center text-fg-muted [&>svg]:size-4">{icon}</span>}
        <span className="min-w-0 flex-1 wrap-anywhere">{children}</span>
        {hint && <span className="shrink-0 text-xs text-fg-faint">{hint === "✓" ? <Check className="size-4 text-accent" aria-label="Selected" /> : hint}</span>}
      </DropdownMenu.Item>
    );
  },
  Separator() {
    return <DropdownMenu.Separator className="my-1 h-px bg-edge" />;
  },
  /** One choice out of several (announced as checked / not checked). */
  RadioGroup: DropdownMenu.RadioGroup,
  RadioItem({ value, children }: { value: string; children: ReactNode }) {
    return (
      <DropdownMenu.RadioItem
        value={value}
        className="flex min-h-9 cursor-pointer select-none items-center gap-2 rounded-control px-2 py-1.5 text-fg outline-none pointer-coarse:min-h-11 data-[highlighted]:bg-hover"
      >
        <span className="flex size-4 items-center justify-center text-accent">
          <DropdownMenu.ItemIndicator>
            <Check className="size-3.5" aria-hidden />
          </DropdownMenu.ItemIndicator>
        </span>
        <span className="min-w-0 flex-1 wrap-anywhere">{children}</span>
      </DropdownMenu.RadioItem>
    );
  },
  Label({ children }: { children: ReactNode }) {
    return <DropdownMenu.Label className="px-2 pb-1 pt-1.5 text-xs font-medium text-fg-muted">{children}</DropdownMenu.Label>;
  },
};

export function EmptyState({ icon, title, children }: { icon?: ReactNode; title: string; children?: ReactNode }) {
  return (
    <div className="flex flex-col items-center justify-center gap-2 px-6 py-16 text-center">
      {icon && <div className="mb-1 text-fg-faint [&>svg]:size-6">{icon}</div>}
      <p className="font-medium">{title}</p>
      {children && <div className="max-w-sm text-[13px] text-fg-muted">{children}</div>}
    </div>
  );
}
