"use client";

import { Button, Dialog } from "@/components/ui";
import { useApp } from "@/lib/store";

/**
 * The one way into bypass mode, for a running session and for a new one alike. Remote devices only
 * learn why they can't (the server refuses it too: BYPASS_MAC_ONLY).
 */
export function BypassDialog({ open, onOpenChange, onConfirm }: { open: boolean; onOpenChange(open: boolean): void; onConfirm(): void }) {
  const remote = useApp((st) => st.me?.remote ?? true);
  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      title="Bypass all permission checks?"
      description="Codex will run any command and edit any file without asking. Only use this in a folder you could lose."
    >
      {remote ? (
        <p className="text-[13px] text-fg-muted">For safety, bypass mode can only be turned on from the Mac itself.</p>
      ) : (
        <div className="flex justify-end gap-2">
          <Button onClick={() => onOpenChange(false)}>Cancel</Button>
          <Button
            variant="danger"
            onClick={() => {
              onOpenChange(false);
              onConfirm();
            }}
          >
            Bypass permissions
          </Button>
        </div>
      )}
    </Dialog>
  );
}
