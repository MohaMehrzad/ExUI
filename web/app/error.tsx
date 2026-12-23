"use client";

import { AlertTriangle } from "lucide-react";
import Link from "next/link";
import { useEffect } from "react";

/** A page failed to render. The rest of the app (and the server) is fine: offer a retry and a way home. */
export default function PageError({ error, retry }: { error: unknown; retry: () => void }) {
  useEffect(() => {
    console.error("[ExUI] page error", error);
  }, [error]);
  const message = error instanceof Error ? error.message : String(error);
  return (
    <main className="flex min-h-dvh flex-col items-center justify-center gap-3 px-6 text-center">
      <AlertTriangle className="size-6 text-warn" aria-hidden />
      <p className="text-[15px] font-medium">Something on this page broke.</p>
      <p className="max-w-md break-words text-[13px] text-fg-muted">{message}</p>
      <div className="mt-1 flex gap-4 text-[13.5px]">
        <button type="button" onClick={() => retry()} className="font-medium text-accent underline-offset-2 hover:underline">
          Try again
        </button>
        <Link href="/" className="text-fg-muted underline-offset-2 hover:underline">
          Back to ExUI
        </Link>
      </div>
    </main>
  );
}
