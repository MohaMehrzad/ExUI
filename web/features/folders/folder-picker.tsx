"use client";

import { useQuery } from "@tanstack/react-query";
import clsx from "clsx";
import { ArrowUp, Eye, EyeOff, Folder, FolderGit2, Home, MousePointerClick } from "lucide-react";
import { useState } from "react";
import { Button, Dialog, IconButton, Spinner } from "@/components/ui";
import { api, qs } from "@/lib/api";
import { useApp } from "@/lib/store";
import type { DirListing } from "@/lib/types";

/** Browse folders on the Mac (works from any device) or use the Finder picker (on the Mac). */
export function FolderPicker({ open, onOpenChange, onPick, initial }: { open: boolean; onOpenChange(o: boolean): void; onPick(path: string): void; initial?: string | null }) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange} title="Choose a folder" description="Codex works inside this folder." className="max-w-xl">
      <PickerBody
        initial={initial ?? "~"}
        onCancel={() => onOpenChange(false)}
        onPick={(p) => {
          onPick(p);
          onOpenChange(false);
        }}
      />
    </Dialog>
  );
}

/** Mounted only while the dialog is open, so it always starts at `initial`. */
function PickerBody({ initial, onPick, onCancel }: { initial: string; onPick(path: string): void; onCancel(): void }) {
  const [path, setPathState] = useState(initial);
  const [draft, setDraft] = useState<string | null>(null);
  const [hidden, setHidden] = useState(false);
  const [finderBusy, setFinderBusy] = useState(false);
  const remote = useApp((s) => s.me?.remote ?? true);
  const { data, error, isFetching } = useQuery({
    queryKey: ["dirs", path, hidden],
    queryFn: () => api.get<DirListing>(`/api/fs/dirs${qs({ path, hidden })}`),
    retry: false,
  });
  const setPath = (p: string) => {
    setPathState(p);
    setDraft(null);
  };
  const input = draft ?? data?.displayPath ?? path;

  const finder = async () => {
    setFinderBusy(true);
    try {
      const r = await api.post<{ path: string | null }>("/api/fs/choose-folder");
      if (r.path) onPick(r.path);
    } finally {
      setFinderBusy(false);
    }
  };

  return (
    <>
      <form
        className="flex gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          setPath(input.trim() || "~");
        }}
      >
        <IconButton type="button" label="Home folder" onClick={() => setPath("~")}>
          <Home className="size-4" />
        </IconButton>
        <IconButton type="button" label="Parent folder" disabled={!data?.parent} onClick={() => data?.parent && setPath(data.parent)}>
          <ArrowUp className="size-4" />
        </IconButton>
        <input
          autoFocus
          value={input}
          onChange={(e) => setDraft(e.target.value)}
          spellCheck={false}
          aria-label="Folder path"
          className="h-8 min-w-0 flex-1 rounded-lg border border-line bg-bg px-2.5 font-mono text-[12.5px] outline-none focus:border-line-strong"
        />
        <IconButton type="button" label={hidden ? "Hide hidden folders" : "Show hidden folders"} onClick={() => setHidden((h) => !h)} active={hidden}>
          {hidden ? <EyeOff className="size-4" /> : <Eye className="size-4" />}
        </IconButton>
      </form>
      <div className="mt-3 h-[min(46dvh,35rem)] overflow-y-auto rounded-well border border-edge short:h-[40dvh]">
        {isFetching && !data ? (
          <div className="flex h-full items-center justify-center">
            <Spinner />
          </div>
        ) : error ? (
          <p className="p-4 text-[13px] text-danger">{(error as Error).message}</p>
        ) : data && data.entries.length === 0 ? (
          <p className="p-4 text-[13px] text-fg-muted">No sub-folders here.</p>
        ) : (
          <ul className="p-1">
            {data?.entries.map((e) => (
              <li key={e.path}>
                <button
                  type="button"
                  onClick={() => setPath(e.path)}
                  onDoubleClick={() => onPick(e.path)}
                  className="flex h-8 w-full items-center gap-2 rounded-lg px-2.5 text-left text-[13.5px] hover:bg-subtle"
                >
                  {e.isGit ? <FolderGit2 className="size-4 shrink-0 text-accent" aria-label="Git repository" /> : <Folder className="size-4 shrink-0 text-fg-faint" />}
                  <span className="truncate">{e.name}</span>
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>
      <div className="mt-4 flex flex-wrap items-center gap-2">
        {!remote && (
          <Button variant="ghost" onClick={finder} loading={finderBusy}>
            <MousePointerClick className="size-4" /> Choose in Finder…
          </Button>
        )}
        <div className="flex-1" />
        <Button variant="secondary" onClick={onCancel}>
          Cancel
        </Button>
        <Button variant="primary" disabled={!data} onClick={() => data && onPick(data.path)}>
          Use <span className={clsx("max-w-[180px] truncate font-mono text-[12px]")}>{data?.displayPath.split("/").pop() || "folder"}</span>
        </Button>
      </div>
    </>
  );
}

export function TrustDialog({ folder, open, onOpenChange, onTrust, busy }: { folder: string; open: boolean; onOpenChange(o: boolean): void; onTrust(): void; busy?: boolean }) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange} title="Trust this folder?" description={<span className="font-mono text-[12.5px]">{folder}</span>}>
      <p className="text-[13.5px] leading-relaxed text-fg-muted">
        Codex hasn&apos;t been used here before. A project&apos;s settings, hooks and MCP servers can run commands on your Mac, so only continue if you trust the files in this folder.
      </p>
      <div className="mt-5 flex justify-end gap-2">
        <Button onClick={() => onOpenChange(false)}>Cancel</Button>
        <Button variant="primary" onClick={onTrust} loading={busy}>
          Trust and start
        </Button>
      </div>
    </Dialog>
  );
}
