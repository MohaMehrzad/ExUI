import type { ReactNode } from "react";
import { GlassPanel } from "@/components/glass";
import { Logo } from "@/components/logo";

/** A standalone screen that also works before the Mac and navigation are available. */
export function AccessPanel({ children, footer }: { children: ReactNode; footer?: ReactNode }) {
  return (
    <main data-glass-scene="" className="relative isolate flex min-h-dvh items-center justify-center overflow-clip px-3 py-5">
      <div aria-hidden="true" data-glass-art="" className="glass-grid" />
      <div data-glass-skip="" className="min-w-0 w-full max-w-[450px]">
        <div className="mb-6 flex items-center justify-center gap-2 short:mb-2">
          <Logo className="size-8" />
          <span className="text-[1.35rem] font-bold tracking-[-.04em]">ExUI</span>
        </div>
        <div className="liquid rounded-sheet px-6 py-7 wrap-anywhere sm:px-9 sm:py-9 short:py-5">
          <GlassPanel />
          {children}
        </div>
        {footer}
      </div>
    </main>
  );
}
