"use client";

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { ArchiveRestore } from "lucide-react";
import Link from "next/link";
import { useState } from "react";
import { create } from "zustand";
import { Button, Dialog, EmptyState, Spinner } from "@/components/ui";
import { api, qs } from "@/lib/api";
import { basename, relativeTime } from "@/lib/format";
import { useCan } from "@/lib/store";
import { errorMessage, toast } from "@/lib/toast";
import type { SessionItem } from "@/lib/types";

/** Open from the sidebar or the palette. */
export const useArchivedDialog = create<{ open: boolean; setOpen(open: boolean): void }>((set) => ({
  open: false,
  setOpen: (open) => set({ open }),
}));

/** Sessions you archived: open one, or bring it back to the sidebar. */
export function ArchivedDialog() {
  const open = useArchivedDialog((s) => s.open);
  const setOpen = useArchivedDialog((s) => s.setOpen);
  return (
    <Dialog open={open} onOpenChange={setOpen} title="Archived sessions" description="Archived sessions stay on your Mac and are hidden from the sidebar.">
      {open && <ArchivedList close={() => setOpen(false)} />}
    </Dialog>
  );
}

function ArchivedList({ close }: { close(): void }) {
  const canChat = useCan("chat");
  const qc = useQueryClient();
  const { data, isLoading, error, refetch } = useQuery({
    queryKey: ["sessions", { archived: true, limit: 300 }],
    queryFn: () => api.get<SessionItem[]>(`/api/sessions${qs({ archived: "true", limit: 300 })}`),
  });
  const [busy, setBusy] = useState<string | null>(null);
  const restore = async (s: SessionItem) => {
    setBusy(s.sessionId);
    try {
      await api.patch(`/api/sessions/${s.sessionId}`, { archived: false });
      await qc.invalidateQueries({ queryKey: ["sessions"] });
      toast.success("Back in the sidebar", { description: s.title });
    } catch (e) {
      toast.error("Couldn't unarchive", errorMessage(e));
    } finally {
      setBusy(null);
    }
  };
  if (isLoading) {
    return (
      <div className="flex justify-center py-8">
        <Spinner />
      </div>
    );
  }
  if (error) {
    return (
      <div role="alert" className="flex items-center justify-between gap-3 py-4 text-[13px]">
        <span className="text-danger">{errorMessage(error)}</span>
        <Button size="sm" onClick={() => void refetch()}>
          Try again
        </Button>
      </div>
    );
  }
  if (!data?.length) return <EmptyState title="Nothing archived">Archive a session from its ⋯ menu to tidy the sidebar.</EmptyState>;
  return (
    <ul className="-mx-2 max-h-[min(60dvh,32rem)] overflow-y-auto">
      {data.map((s) => (
        <li key={s.sessionId} className="flex items-center gap-2 rounded-control px-2 hover:bg-hover">
          <Link href={`/s?id=${s.sessionId}`} onClick={close} className="flex min-h-10 min-w-0 flex-1 items-center gap-3 text-[13.5px]">
            <span className="min-w-0 flex-1 truncate">{s.title}</span>
            <span className="shrink-0 text-[12px] text-fg-faint">{basename(s.cwd)}</span>
            <span className="w-10 shrink-0 text-right text-[12px] tabular-nums text-fg-faint">{relativeTime(s.updatedAt)}</span>
          </Link>
          {canChat && (
            <Button size="sm" variant="ghost" loading={busy === s.sessionId} onClick={() => void restore(s)} aria-label={`Unarchive ${s.title}`}>
              <ArchiveRestore className="size-3.5" aria-hidden /> Unarchive
            </Button>
          )}
        </li>
      ))}
    </ul>
  );
}
