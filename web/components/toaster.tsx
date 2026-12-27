"use client";

import clsx from "clsx";
import { CircleAlert, CircleCheck, X } from "lucide-react";
import { useEffect, useState } from "react";
import { useToasts, type Toast } from "@/lib/toast";

function ToastItem({ t }: { t: Toast }) {
  const dismiss = useToasts((s) => s.dismiss);
  const [busy, setBusy] = useState(false);
  const [hovered, setHovered] = useState(false);
  useEffect(() => {
    if (!t.duration || hovered || busy) return;
    const timer = setTimeout(() => dismiss(t.id), t.duration);
    return () => clearTimeout(timer);
  }, [t.id, t.duration, hovered, busy, dismiss]);
  return (
    <div
      role={t.tone === "error" ? "alert" : "status"}
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
      className="glass-float pointer-events-auto flex w-full items-start gap-2.5 rounded-well border border-edge px-3.5 py-3 animate-in"
    >
      {t.tone === "success" && <CircleCheck className="mt-0.5 size-4 shrink-0 text-ok" aria-hidden />}
      {t.tone === "error" && <CircleAlert className="mt-0.5 size-4 shrink-0 text-danger" aria-hidden />}
      <div className="min-w-0 flex-1">
        <p className="text-[13px] font-medium leading-snug">{t.title}</p>
        {t.description && <p className="mt-0.5 break-words text-[12.5px] leading-snug text-fg-muted">{t.description}</p>}
      </div>
      {t.action && (
        <button
          type="button"
          disabled={busy}
          onClick={async () => {
            setBusy(true);
            try {
              await t.action?.run();
            } finally {
              dismiss(t.id);
            }
          }}
          className="-my-0.5 shrink-0 rounded-md px-2 py-0.5 text-[13px] font-medium text-accent hover:bg-accent-soft disabled:opacity-50"
        >
          {t.action.label}
        </button>
      )}
      <button type="button" aria-label="Dismiss" onClick={() => dismiss(t.id)} className="-mr-1 shrink-0 rounded p-0.5 text-fg-faint hover:text-fg">
        <X className="size-3.5" />
      </button>
    </div>
  );
}

/** Bottom-center on phones, bottom-right on larger screens; above the composer. */
export function Toaster() {
  const toasts = useToasts((s) => s.toasts);
  return (
    <div
      aria-live="polite"
      className={clsx(
        "pointer-events-none fixed inset-x-3 bottom-[calc(var(--view-bottom)+max(12px,env(safe-area-inset-bottom)))] z-[60] flex flex-col items-stretch gap-2",
        "sm:inset-x-auto sm:right-4 sm:w-[360px]",
      )}
    >
      {toasts.map((t) => (
        <ToastItem key={t.id} t={t} />
      ))}
    </div>
  );
}
