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
  const qc = useQueryClient();
  const canApprove = useCan("devices");
  const { data } = useQuery({
    queryKey: ["auth-codes"],
    queryFn: () => api.get<PendingCodeInfo[]>("/api/auth/codes"),
    enabled: canApprove,
    refetchInterval: () => (typeof document !== "undefined" && document.visibilityState === "visible" ? 4000 : false),
  });
  const [dismissed, setDismissed] = useState<string[]>([]);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const pending = (data ?? []).filter((c) => !dismissed.includes(c.code));
  if (!canApprove || !pending.length) return null;
  const c = pending[0]!;
  const approve = async () => {
    setBusy(c.code);
    setError(null);
    try {
      await api.post("/api/auth/approve", { code: c.code });
      qc.invalidateQueries({ queryKey: ["auth-codes"] });
      qc.invalidateQueries({ queryKey: ["devices"] });
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(null);
    }
  };
  return (
    <div role="alertdialog" aria-label="Device sign-in request" className="glass-float fixed bottom-4 right-4 z-50 w-[min(360px,calc(100vw-32px))] rounded-pane border border-edge p-4">
      <div className="flex items-start gap-3">
        <div className="mt-0.5 rounded-control bg-hover p-2">
          <Smartphone className="size-4" aria-hidden />
        </div>
        <div className="min-w-0 flex-1">
          <p className="font-medium">{c.deviceName} wants to sign in</p>
          <p className="mt-0.5 text-[13px] text-fg-muted">
            Approve only if that device shows <span className="font-mono font-semibold text-fg">{c.code}</span>.
            {c.remote ? " It connects remotely." : ""}
          </p>
          {error && <p className="mt-1 text-[13px] text-danger">{error}</p>}
          <div className="mt-3 flex gap-2">
            <Button size="sm" variant="primary" loading={busy === c.code} onClick={approve}>
              Approve
            </Button>
            <Button size="sm" variant="ghost" onClick={() => setDismissed((d) => [...d, c.code])}>
              Ignore
            </Button>
          </div>
        </div>
      </div>
    </div>
  );
}
