"use client";

// Long CLI operations (installs, updates, doctor, clean-up) run as server jobs; their progress
// arrives over the WebSocket. This shows one job: status, the latest output lines and Cancel.

import { useQueryClient } from "@tanstack/react-query";
import clsx from "clsx";
import { CircleAlert, CircleCheck } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Button, Spinner } from "@/components/ui";
import { api } from "@/lib/api";
import { useJobs } from "@/lib/control/queries";
import { errorMessage, toast } from "@/lib/toast";
import type { JobInfo } from "@/lib/types";

export function useJob(id: string | null): JobInfo | null {
  const { data } = useJobs();
  return id ? (data?.jobs.find((j) => j.id === id) ?? null) : null;
}

export function JobProgress({ job, onDone, compact }: { job: JobInfo; onDone?(job: JobInfo): void; compact?: boolean }) {
  const [showLog, setShowLog] = useState(!compact);
  const logRef = useRef<HTMLPreElement>(null);
  const notified = useRef(false);

  useEffect(() => {
    if (job.status !== "running" && !notified.current) {
      notified.current = true;
      onDone?.(job);
    }
  }, [job, onDone]);

  useEffect(() => {
    const el = logRef.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [job.log.length, showLog]);

  const running = job.status === "running";
  return (
    <div className="rounded-lg border border-line bg-subtle/60 px-3 py-2.5" aria-live="polite">
      <div className="flex items-center gap-2 text-[13px]">
        {running ? (
          <Spinner className="size-3.5" />
        ) : job.status === "succeeded" ? (
          <CircleCheck className="size-4 text-ok" aria-hidden />
        ) : (
          <CircleAlert className="size-4 text-danger" aria-hidden />
        )}
        <span className="min-w-0 flex-1 truncate font-medium">
          {job.title}
          {job.status === "succeeded" && " — done"}
          {job.status === "failed" && " — failed"}
          {job.status === "cancelled" && " — cancelled"}
        </span>
        {job.log.length > 0 && (
          <button type="button" className="text-[12px] text-fg-muted hover:text-fg" onClick={() => setShowLog((v) => !v)} aria-expanded={showLog}>
            {showLog ? "Hide output" : "Show output"}
          </button>
        )}
        {running && (
          <Button size="sm" variant="ghost" onClick={() => api.post(`/api/control/jobs/${job.id}/cancel`).catch(() => {})}>
            Cancel
          </Button>
        )}
      </div>
      {job.error && <p className="mt-1 break-words text-[12.5px] text-danger">{job.error}</p>}
      {showLog && job.log.length > 0 && (
        <pre ref={logRef} className={clsx("mt-2 max-h-48 overflow-auto whitespace-pre-wrap break-words rounded-md bg-surface px-2.5 py-2 font-mono text-[11.5px] leading-relaxed text-fg-muted")}>
          {job.log.join("\n")}
        </pre>
      )}
    </div>
  );
}

/** Starts a job request and tracks it. */
export function useJobRunner() {
  const qc = useQueryClient();
  const [jobId, setJobId] = useState<string | null>(null);
  const job = useJob(jobId);
  return {
    job,
    start: async (req: () => Promise<{ job: JobInfo }>) => {
      const r = await req();
      // Seed the cache; later updates arrive over the WebSocket.
      qc.setQueryData<{ jobs: JobInfo[] }>(["control", "jobs"], (old) => ({
        jobs: [r.job, ...(old?.jobs ?? []).filter((j) => j.id !== r.job.id)],
      }));
      setJobId(r.job.id);
      return r.job;
    },
    /** Like start, but failures to start become an error toast. Returns false on failure. */
    run: async (label: string, req: () => Promise<{ job: JobInfo }>) => {
      try {
        const r = await req();
        qc.setQueryData<{ jobs: JobInfo[] }>(["control", "jobs"], (old) => ({
          jobs: [r.job, ...(old?.jobs ?? []).filter((j) => j.id !== r.job.id)],
        }));
        setJobId(r.job.id);
        return true;
      } catch (e) {
        toast.error(label, errorMessage(e));
        return false;
      }
    },
    clear: () => setJobId(null),
  };
}
