"use client";

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Smartphone } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/ui";
import { api } from "@/lib/api";
import { useCan } from "@/lib/store";
import type { PendingCodeInfo } from "@/lib/types";

/**
 * Shows "a new device wants to sign in" with the code to compare, on every signed-in device
 * that may approve devices.
 */
export function DeviceRequests() {
  const canApprove = useCan("devices");
  const { data } = useQuery({
    queryKey: ["auth-codes"],
    queryFn: () => api.get<PendingCodeInfo[]>("/api/auth/codes"),
    enabled: canApprove,
    refetchInterval: () => (typeof document !== "undefined" && document.visibilityState === "visible" ? 4000 : false),
  });
  const [dismissed, setDismissed] = useState<string[]>([]);
  const pending = (data ?? []).filter((c) => !dismissed.includes(c.code));
  if (!canApprove || !pending.length) return null;
  const c = pending[0]!;
  return <DeviceRequest key={c.code} device={c} dismiss={() => setDismissed((d) => [...d, c.code])} />;
}

// A new request must never inherit keyboard focus, a busy state or an error from another device.
function DeviceRequest({ device: c, dismiss }: { device: PendingCodeInfo; dismiss(): void }) {
  const qc = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const approve = async () => {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      await api.post("/api/auth/approve", { code: c.code });
      dismiss();
      qc.invalidateQueries({ queryKey: ["auth-codes"] });
      qc.invalidateQueries({ queryKey: ["devices"] });
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div role="alertdialog" aria-label="Device sign-in request" className="glass-float fixed bottom-[calc(var(--view-bottom)+1rem)] right-4 z-50 max-h-[calc(var(--view-height)-2rem)] w-[min(380px,calc(100vw-32px))] overflow-y-auto overscroll-contain rounded-pane border border-edge p-4">
      <div className="flex items-start gap-3">
        <div className="mt-0.5 rounded-control bg-hover p-2">
          <Smartphone className="size-4" aria-hidden />
        </div>
        <div className="min-w-0 flex-1">
          <p className="text-[.94rem] font-semibold wrap-anywhere"><bdi>{c.deviceName}</bdi> wants to sign in</p>
          <p className="mt-1 text-[.85rem] leading-relaxed text-fg-muted">
            Approve only if that device shows <span className="font-mono font-semibold text-fg">{c.code}</span>.
            {c.remote ? " It connects remotely." : ""}
          </p>
          {error && <p role="alert" className="mt-1 text-[.82rem] wrap-anywhere text-danger">{error}</p>}
          <div className="mt-3 flex flex-wrap gap-2">
            <Button variant="primary" loading={busy} onClick={approve}>
              Approve
            </Button>
            <Button variant="ghost" disabled={busy} onClick={dismiss}>
              Ignore
            </Button>
          </div>
        </div>
      </div>
    </div>
  );
}
