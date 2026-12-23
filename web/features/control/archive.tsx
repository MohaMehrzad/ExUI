"use client";

import { useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { Notice, Section } from "@/components/control/kit";
import { Button, Dialog } from "@/components/ui";
import { api } from "@/lib/api";
import { plural, shortPath } from "@/lib/format";
import { useCan } from "@/lib/store";
import { errorMessage, toast } from "@/lib/toast";

type Preview = { sessions: { id: string; title: string }[]; skipped: number; hasMore: boolean };
type Result = { archived: string[]; failed: string[] };
const route = "/api/control/cli/purge";

export function ProjectArchive({ project }: { project: string }) {
  const qc = useQueryClient();
  const canConfigure = useCan("configure");
  const [preview, setPreview] = useState<Preview | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  if (!canConfigure) return null;

  const load = async () => {
    setBusy(true);
    setError("");
    try {
      setPreview(await api.post<Preview>(route, { project, dryRun: true }));
    } catch (e) {
      toast.error("Couldn’t load the preview", errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  const archive = async () => {
    if (!preview || !preview.sessions.length || busy) return;
    setBusy(true);
    setError("");
    try {
      const ids = preview.sessions.map((s) => s.id);
      const result = await api.post<Result>(route, { project, dryRun: false, ids });
      setPreview(null);
      if (result.failed.length) {
        toast.error(`${result.archived.length} archived, ${result.failed.length} skipped`, "Review a fresh preview to see which sessions remain.");
      } else toast.success(`Archived ${plural(result.archived.length, "session")}`);
    } catch (e) {
      // A dropped response could follow a partial archive. Require a new preview.
      setError(errorMessage(e));
    } finally {
      void qc.invalidateQueries({ queryKey: ["sessions"] });
      void qc.invalidateQueries({ queryKey: ["archived"] });
      setBusy(false);
    }
  };

  return (
    <Section title="Archive inactive sessions" description="Review up to ten conversations at a time. ExUI skips pinned and active sessions. You can restore archived conversations from the sidebar.">
      <div className="py-3">
        <Button size="sm" loading={busy && !preview} onClick={load}>Preview sessions</Button>
      </div>
      <Dialog open={!!preview} onOpenChange={(o) => { if (!o && !busy) setPreview(null); }} title="Review inactive sessions" description={shortPath(project)}>
        {preview && <>
          <p className="mb-3 text-[13px] text-fg-muted">{preview.sessions.length ? "These conversations will move to the Codex archive." : "No inactive conversations to archive."} {preview.skipped > 0 ? `${preview.skipped} skipped.` : ""}</p>
          <ul className="max-h-[40dvh] divide-y divide-line overflow-y-auto">
            {preview.sessions.map((s) => <li key={s.id} className="break-words py-2 text-[13px]">{s.title || s.id}</li>)}
          </ul>
          {preview.hasMore && <Notice>Additional sessions are available for a separate review.</Notice>}
          {error && <Notice tone="warn">{error}</Notice>}
          <div className="mt-4 flex justify-end gap-2">
            <Button variant="ghost" disabled={busy} onClick={() => setPreview(null)}>Cancel</Button>
            {error ? <Button loading={busy} onClick={load}>Refresh preview</Button> : preview.sessions.length > 0 && (
              <Button variant="primary" loading={busy} onClick={archive}>Archive {plural(preview.sessions.length, "session")}</Button>
            )}
          </div>
        </>}
      </Dialog>
    </Section>
  );
}
