"use client";

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import clsx from "clsx";
import { useState } from "react";
import { Button, Dialog } from "@/components/ui";
import { api, ApiError, qs } from "@/lib/api";
import { useCan } from "@/lib/store";
import { errorMessage } from "@/lib/toast";
import type { ProjectMemory } from "@/lib/types/generated/ProjectMemory";
import type { ProjectMemoryChange } from "@/lib/types/generated/ProjectMemoryChange";
import type { ProjectMemoryEntry } from "@/lib/types/generated/ProjectMemoryEntry";
import type { ProjectMemoryPreview } from "@/lib/types/generated/ProjectMemoryPreview";

type Change = Exclude<ProjectMemoryChange, { action: "preview" }>;
const input = "well min-h-10 w-full min-w-0 rounded-control border border-well-edge px-2.5 py-2 text-[13px]";
const statuses = {
  current: "Current", stale: "Source changed", suspect: "Related file changed", expired: "Expired",
};

export function TeamMemory({ project }: { project: string | null }) {
  const [open, setOpen] = useState(false);
  const canConfigure = useCan("configure");
  if (!canConfigure) return null;
  return (
    <div>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="font-medium">Project memory</h3>
        {project && <Button type="button" size="sm" className="min-h-9" onClick={() => setOpen(true)}>Manage memory</Button>}
      </div>
      <p className="mt-1 text-[12px] text-fg-muted">{project
        ? "Notes and approved sources follow this project’s sharing policy. Changes to memory are saved separately."
        : "Choose a trusted project to share decisions and source evidence."}</p>
      {open && project && <MemoryDialog key={project} project={project} close={() => setOpen(false)} />}
    </div>
  );
}

function MemoryDialog({ project, close }: { project: string; close(): void }) {
  const url = "/api/control/team-memory" + qs({ project });
  const cache = useQueryClient();
  const queryKey = ["team-memory", project];
  // Local drafts and previews never enter localStorage or another project's cache.
  const [editing, setEditing] = useState<{ record?: ProjectMemoryEntry; revision: number; scope: string } | null>(null);
  const [confirm, setConfirm] = useState<string | null>(null);
  const [notice, setNotice] = useState("");
  const memory = useQuery({
    queryKey, queryFn: () => api.get<ProjectMemory>(url), retry: false,
    refetchOnWindowFocus: false, refetchOnReconnect: false, gcTime: 0, networkMode: "always",
  });
  const scope = editing?.scope ?? memory.data?.scope;
  const mutationUrl = url + "&scope=" + encodeURIComponent(scope ?? "");
  const change = useMutation({
    mutationFn: (body: Change) => api.post<ProjectMemory>(mutationUrl, body),
    retry: false, gcTime: 0, networkMode: "always",
    onSuccess: async (next, request) => {
      await cache.cancelQueries({ queryKey });
      cache.setQueryData(queryKey, next);
      setEditing(null);
      setConfirm(null);
      setNotice(request.action === "delete" ? "Note removed." : request.action === "save" ? "Approved note saved." : "Sharing policy saved.");
    },
  });
  const conflict = change.error instanceof ApiError && change.error.status === 409;
  const reload = () => {
    setConfirm(null);
    setNotice("");
    setEditing(null);
    change.reset();
    void memory.refetch();
  };
  const data = memory.data;
  const disabled = change.isPending || memory.isFetching || conflict || !scope;
  const shared = data?.chatgpt && data.antigravity;
  const edit = (record: ProjectMemoryEntry | "new" | null) => {
    setConfirm(null);
    setNotice("");
    change.reset();
    setEditing(data && record ? { record: record === "new" ? undefined : record, revision: data.revision, scope: data.scope } : null);
  };
  return (
    <Dialog open nested onOpenChange={(v) => { if (!v && !change.isPending) close(); }} title="Project memory" className="sm:max-w-xl"
      description={<span className="break-all">{project}</span>}>
      <div className="space-y-3 pt-2 text-[13px] [overflow-wrap:anywhere]">
        {memory.isFetching && <p role="status">Checking notes and source files…</p>}
        {memory.isError && <div role="alert" className="space-y-2 text-danger">
          <p>{errorMessage(memory.error)}</p>
          <Button type="button" onClick={reload}>Try again</Button>
        </div>}
        {data && !memory.isError && (editing ? (
          <MemoryEditor url={mutationUrl} record={editing.record} revision={editing.revision}
            shared={!!shared} save={(body) => change.mutate(body)} disabled={disabled} cancel={() => edit(null)} />
        ) : (
          <>
            <div className="well space-y-2 rounded-well border border-well-edge p-3">
              <h3 className="font-semibold">{shared ? "Sharing with both accounts" : "Local notes only"}</h3>
              <p className="text-[12px] leading-relaxed text-fg-muted">
                Sharing applies to this folder. At a Git checkout root, branches and worktrees have separate notes.
                When enabled, teams may send current notes, source paths and approved file text to ChatGPT and Antigravity, including Claude.
                Custom Codex providers cannot use shared notes. Private notebooks stay separate. Revoking access cannot recall material already sent.
              </p>
              <Button type="button" size="sm" className="min-h-9" disabled={disabled}
                onClick={() => change.mutate({ action: "policy", expectedRevision: data.revision, chatgpt: !shared, antigravity: !shared })}>
                {shared ? "Stop sharing" : "Allow both accounts"}
              </Button>
            </div>
            <div className="flex flex-wrap items-center gap-2">
              <h3 className="mr-auto font-medium">Approved notes · {data.entries.length}/64</h3>
              <Button type="button" variant="ghost" size="sm" className="min-h-9" disabled={change.isPending || memory.isFetching} onClick={reload}>Refresh</Button>
              <Button type="button" variant="primary" size="sm" className="min-h-9" disabled={disabled || data.entries.length >= 64} onClick={() => edit("new")}>Add note</Button>
            </div>
            {notice && <p className="text-ok" role="status">{notice}</p>}
            {!data.entries.length && <p className="text-fg-muted">Save decisions or approved project facts for future work. Notes expire after 90 days.</p>}
            {data.entries.map((record) => (
              <article key={record.id} className="space-y-1.5 rounded-well border border-edge p-3">
                <div className="flex flex-wrap justify-between gap-1 text-[12px]">
                  <strong className={record.status === "current" ? "text-ok" : "text-warn"}>{statuses[record.status]}{record.status !== "current" && " · Withheld"}</strong>
                  <span className="text-fg-muted">Revision {record.revision} · Expires {new Date(record.expiresAt).toLocaleDateString()}</span>
                </div>
                <p dir="auto" className="whitespace-pre-wrap">{record.text}</p>
                {record.anchor && <p className="text-[12px] text-fg-muted">{record.includeSource ? "File text approved" : "Check only"} · {record.anchor}</p>}
                {!!record.dependencies.length && <p className="text-[12px] text-fg-muted">Related · {record.dependencies.join(", ")}</p>}
                <div className="flex flex-wrap items-center justify-end gap-2">
                  {confirm === record.id ? <>
                    <p className="mr-auto">Remove this note?</p>
                    <Button type="button" size="sm" className="min-h-9" disabled={disabled} onClick={() => setConfirm(null)}>Cancel</Button>
                    <Button type="button" size="sm" className="min-h-9" variant="danger" disabled={disabled}
                      onClick={() => change.mutate({ action: "delete", expectedRevision: data.revision, id: record.id })}>Confirm removal</Button>
                  </> : <>
                    <Button type="button" size="sm" className="min-h-9" variant="ghost" disabled={disabled} onClick={() => setConfirm(record.id)}>Remove</Button>
                    <Button type="button" size="sm" className="min-h-9" disabled={disabled} onClick={() => edit(record)}>Review and edit</Button>
                  </>}
                </div>
              </article>
            ))}
          </>
        ))}
        {change.isPending && <p role="status">Saving…</p>}
        {change.isError && <div className="space-y-2 rounded-control bg-warn-soft p-3 text-warn" role="alert">
          <p>{errorMessage(change.error)}</p>
          {conflict && <Button type="button" onClick={reload}>{editing ? "Discard draft and reload" : "Reload memory"}</Button>}
        </div>}
      </div>
    </Dialog>
  );
}

function MemoryEditor({ url, record, revision, shared, disabled, save, cancel }: {
  url: string; record?: ProjectMemoryEntry; revision: number; shared: boolean; disabled: boolean;
  save(request: Change): void; cancel(): void;
}) {
  const [text, setText] = useState(record?.text ?? "");
  const [source, setSource] = useState(record?.anchor ?? "");
  const [related, setRelated] = useState(record?.dependencies.join("\n") ?? "");
  const [include, setInclude] = useState(record?.includeSource ?? false);
  const [approved, setApproved] = useState(false);
  const anchor = source.trim();
  const dependencies = related.split("\n").map((path) => path.trim()).filter(Boolean);
  const preview = useMutation({
    mutationFn: (request: Extract<ProjectMemoryChange, { action: "preview" }>) => api.post<ProjectMemoryPreview>(url, request),
    gcTime: 0, retry: false, networkMode: "always",
  });
  const content = preview.variables?.anchor === anchor ? preview.data : null;
  const bytes = new TextEncoder().encode(text.trim()).length;
  const duplicates = new Set([anchor, ...dependencies]).size !== dependencies.length + 1;
  const invalid = !bytes || bytes > 2000 || dependencies.length > 3 || duplicates ||
    (!anchor && dependencies.length > 0) || (include && (!anchor || !content || !approved));
  const busy = disabled || preview.isPending;
  return (
    <div className="space-y-3">
      <label className="block space-y-1">
        <span className="flex flex-wrap justify-between gap-1 font-medium">Project fact or decision <span className={clsx("text-[12px]", bytes > 2000 ? "text-warn" : "text-fg-muted")}>{bytes}/2,000 bytes</span></span>
        <textarea aria-label="Project fact or decision" className={input} rows={4} value={text} disabled={busy} onChange={(e) => setText(e.target.value)} />
      </label>
      <label className="block space-y-1">
        <span className="font-medium">Source file · optional</span>
        <input aria-label="Source file" className={input} placeholder="src/example.ts" value={source} disabled={busy}
          onChange={(e) => { setSource(e.target.value); setApproved(false); preview.reset(); }} />
      </label>
      <p className="text-[12px] text-fg-muted">
        Use project-relative text files up to 16 KiB. Changes to the source or related files withhold the note until you review it.
      </p>
      {(anchor || related || include) && (
        <>
          <label className="block space-y-1">
            <span className="font-medium">Related files · optional</span>
            <textarea aria-label="Related files" placeholder="Up to three paths, one per line" rows={2} className={input} value={related}
              disabled={busy} onChange={(e) => setRelated(e.target.value)} />
          </label>
          {(duplicates || dependencies.length > 3 || (!anchor && (dependencies.length > 0 || include))) &&
            <p className="text-warn" role="alert">Enter one source file and up to three different related files.</p>}
          <label className="flex min-h-9 cursor-pointer items-center gap-2">
            <input type="checkbox" className="size-4 shrink-0 accent-accent" checked={include} disabled={busy}
              onChange={(e) => { setInclude(e.target.checked); setApproved(false); preview.reset(); }} />
            Include the source file’s text with this note
          </label>
          {include && <div className="space-y-2 rounded-well border border-edge p-3">
            <Button type="button" size="sm" className="min-h-9" disabled={!anchor || busy} loading={preview.isPending}
              onClick={() => { setApproved(false); preview.mutate({ action: "preview", anchor, expectedRevision: revision }); }}>Preview source</Button>
            {preview.isError && <p className="text-warn" role="alert">{errorMessage(preview.error)}</p>}
            {content && <>
              <pre className="well max-h-60 overflow-auto whitespace-pre-wrap rounded-control p-2 text-xs" tabIndex={0}>{content.text}</pre>
              <label className="flex min-h-9 cursor-pointer items-center gap-2">
                <input type="checkbox" className="size-4 shrink-0 accent-accent" checked={approved} disabled={busy} onChange={(e) => setApproved(e.target.checked)} />
                I approve this version for both accounts when sharing is on
              </label>
            </>}
          </div>}
        </>
      )}
      <p className="text-[12px] leading-relaxed text-fg-muted">
        {shared ? "ChatGPT and Antigravity can receive approved notes now." : "Sharing is off. Enabling it later makes approved notes available to both accounts."}
        {" "}Leave out credentials and private data. Saving renews approval for 90 days.
      </p>
      <div className="flex flex-wrap justify-end gap-2">
        <Button type="button" variant="ghost" disabled={busy} onClick={cancel}>Cancel</Button>
        <Button type="button" variant="primary" disabled={busy || invalid} onClick={() => save({
          action: "save", id: record?.id, expectedRevision: revision, text: text.trim(), anchor: anchor || null,
          dependencies, includeSource: include, sourceDigest: include ? content?.digest : null,
        })}>Approve note</Button>
      </div>
    </div>
  );
}
