"use client";

import Link from "next/link";
import { useEffect } from "react";
import { AccessPanel } from "@/components/access-panel";
import { Button } from "@/components/ui";

/** A page failed to render. The rest of the app (and the server) is fine: offer a retry and a way home. */
export default function PageError({ error, retry }: { error: unknown; retry: () => void }) {
  useEffect(() => {
    console.error("[ExUI] page error", error);
  }, [error]);
  const message = error instanceof Error ? error.message : String(error);
  return (
    <AccessPanel>
      <h1 className="text-2xl font-semibold tracking-[-.04em]">This page couldn’t load</h1>
      <p className="mt-2 text-sm leading-relaxed text-fg-muted">Try again or return to your sessions.</p>
      {message && (
        <details className="mt-3 text-sm text-fg-muted">
          <summary className="cursor-pointer py-2 font-medium">Error details</summary>
          <p className="max-h-[28dvh] overflow-auto font-mono text-xs">{message}</p>
        </details>
      )}
      <div className="mt-4 flex flex-wrap items-center gap-4 text-sm">
        <Button variant="primary" onClick={() => retry()}>Try again</Button>
        <Link href="/" className="py-2 text-accent underline-offset-2 hover:underline">Back to ExUI</Link>
      </div>
    </AccessPanel>
  );
}
