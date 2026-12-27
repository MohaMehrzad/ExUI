"use client";

// Long CLI operations (installs, updates, doctor, clean-up) run as server jobs; their progress
// arrives over the WebSocket. This shows one job: status, the latest output lines and Cancel.

import { useQueryClient } from "@tanstack/react-query";
import clsx from "clsx";
import { CircleAlert, CircleCheck } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Button, Spinner } from "@/components/ui";
import { api } from "@/lib/api";
import { recordJob, useJobs } from "@/lib/control/queries";
import { errorMessage, toast } from "@/lib/toast";
import type { JobInfo } from "@/lib/types";

export function useJob(id: string | null): JobInfo | null {
  const { data } = useJobs();
  return id ? (data?.jobs.find((j) => j.id === id) ?? null) : null;
}

export function JobProgress({ job, onDone, compact }: { job: JobInfo; onDone?(job: JobInfo): void; compact?: boolean }) {
  const [showLog, setShowLog] = useState(!compact);
  const logRef = useRef<HTMLPreElement>(null);
  const qc = useQueryClient();
  const notified = useRef<string | null>(null);
  const pending = useRef<string | null>(null);
  const [cancellation, setCancellation] = useState<{ id: string; error?: string } | null>(null);
  const current = cancellation?.id === job.id ? cancellation : null;
  const cancel = async () => {
    if (pending.current === job.id) return;
    pending.current = job.id;
    setCancellation({ id: job.id });
    try {
      await api.post(`/api/control/jobs/${job.id}/cancel`);
    } catch (e) {
      if (pending.current === job.id) {
        pending.current = null;
        setCancellation({ id: job.id, error: errorMessage(e) });
      }
    } finally {
      // Acknowledgement is not the terminal state. Observe the actual outcome.
      void qc.invalidateQueries({ queryKey: ["control", "jobs"] });
    }
  };

  useEffect(() => {
    if (job.status !== "running" && notified.current !== job.id) {
      notified.current = job.id;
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
          <Button size="sm" variant="ghost" disabled={!!current && !current.error} onClick={cancel}>
            {current && !current.error ? "Cancelling…" : "Cancel"}
          </Button>
        )}
      </div>
      {running && current?.error && <p role="alert" className="mt-1 break-words text-[12.5px] text-danger">Couldn’t cancel. {current.error}</p>}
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
  // A rejected start must not hide an earlier operation still in flight.
  const issued = useRef(0);
  const selected = useRef(0);
  const start = async (req: () => Promise<{ job: JobInfo }>) => {
    const call = ++issued.current;
    const { job: started } = await req();
    const current = recordJob(qc, started, true);
    if (call > selected.current) {
      selected.current = call;
      setJobId(current.id);
    }
    return current;
  };
  return {
    job,
    start,
    /** Like start, but failures to start become an error toast. Returns false on failure. */
    run: async (label: string, req: () => Promise<{ job: JobInfo }>) => {
      try {
        await start(req);
        return true;
      } catch (e) {
        toast.error(label, errorMessage(e));
        return false;
      }
    },
    clear: () => { selected.current = ++issued.current; setJobId(null); },
  };
}
