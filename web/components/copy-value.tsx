"use client";

import { useState } from "react";
import { Button, Dialog } from "@/components/ui";
import { toast } from "@/lib/toast";

/** Keep the original, unabridged value available after a menu closes or the browser refuses clipboard access. */
export function useCopyValue(label: string, value: string) {
  const [manual, setManual] = useState<string | null>(null);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(value);
      toast.success(`${label} copied`);
    } catch {
      setManual(value);
    }
  };

  const dialog = manual === null ? null : (
    <Dialog open onOpenChange={(open) => { if (!open) setManual(null); }}
      title="Copy manually" description="Your browser couldn’t copy this automatically. Select the text below and use Copy.">
      <textarea readOnly aria-label={label} value={manual} rows={3}
        onFocus={(event) => event.currentTarget.select()}
        className="w-full resize-y rounded-control border border-edge bg-surface px-3 py-2 font-mono text-sm focus-visible:ring-2 focus-visible:ring-accent" />
      <div className="mt-4 flex justify-end">
        <Button variant="primary" onClick={() => setManual(null)}>Done</Button>
      </div>
    </Dialog>
  );
  return { copy, dialog };
}
