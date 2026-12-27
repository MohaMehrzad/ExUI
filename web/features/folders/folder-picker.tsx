"use client";

import { useQuery } from "@tanstack/react-query";
import { ArrowRight, ArrowUp, ChevronRight, Eye, EyeOff, Folder, FolderGit2, FolderOpen, Home, Monitor, ShieldAlert } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Button, Dialog, IconButton, Spinner } from "@/components/ui";
import { api, qs } from "@/lib/api";
import { basename } from "@/lib/format";
import { errorMessage } from "@/lib/toast";
import { useApp } from "@/lib/store";
import type { DirListing } from "@/lib/types";

/** Browse folders on the Mac (works from any device) or use the Finder picker (on the Mac). */
export function FolderPicker({ open, onOpenChange, onPick, initial, terminal = false }: {
  open: boolean;
  onOpenChange(o: boolean): void;
  onPick(path: string): void;
  initial?: string | null;
  terminal?: boolean;
}) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange} title="Choose a folder"
      description={terminal ? "Codex will open in a terminal in the folder you choose." : "Open your project folder, then select Use."}
      className="folder-picker max-w-xl">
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
  const [checking, setChecking] = useState(false);
  const [pickError, setPickError] = useState("");
  const revision = useRef(0);
  const listing = useRef<HTMLDivElement>(null);
  useEffect(() => () => { revision.current++; }, []);
  const invalidatePick = () => {
    revision.current++;
    setChecking(false);
    setFinderBusy(false);
    setPickError("");
  };
  const remote = useApp((s) => s.me?.remote ?? true);
  const { data, error, isFetching, refetch } = useQuery({
    queryKey: ["dirs", path, hidden],
    queryFn: () => api.get<DirListing>(`/api/fs/dirs${qs({ path, hidden })}`),
    retry: false,
  });
  const setPath = (p: string) => {
    invalidatePick();
    if (listing.current) {
      listing.current.scrollTop = 0;
      listing.current.focus({ preventScroll: true });
    }
    if (path === p && error) void refetch();
    setPathState(p);
    setDraft(null);
  };
  const input = draft ?? data?.displayPath ?? path;
  const editing = draft !== null && draft !== data?.displayPath;
  const currentName = input === "~" ? "Home" : input === "/" ? "Mac" : basename(input) || "folder";
  const parent = data?.parent;
  const outsideHome = data && data.path !== data.home && !data.path.startsWith(data.home.replace(/\/$/, "") + "/");

  const confirm = async () => {
    if (checking || finderBusy) return;
    const requested = input;
    if (!requested) return;
    const ticket = ++revision.current;
    setChecking(true);
    setPickError("");
    try {
      const result = await api.get<DirListing>(`/api/fs/dirs${qs({ path: requested, hidden })}`);
      if (ticket === revision.current) onPick(result.path);
    } catch (e) {
      if (ticket === revision.current) setPickError(errorMessage(e));
    } finally {
      if (ticket === revision.current) setChecking(false);
    }
  };

  const finder = async () => {
    if (checking || finderBusy) return;
    const ticket = ++revision.current;
    setPickError("");
    setFinderBusy(true);
    try {
      const r = await api.post<{ path: string | null }>("/api/fs/choose-folder");
      if (ticket === revision.current && r.path) onPick(r.path);
    } catch (e) {
      if (ticket === revision.current) setPickError(errorMessage(e));
    } finally {
      if (ticket === revision.current) setFinderBusy(false);
    }
  };

  return (
    <>
      <div className="folder-bar flex min-h-10 items-center gap-0.5 text-sm">
        <button type="button" className="tap flex min-h-9 shrink-0 items-center gap-1.5 rounded-full px-2 font-semibold hover:bg-hover pointer-coarse:min-h-11"
          aria-label="Home folder" onClick={() => setPath("~")}>
          <Home className="size-4" aria-hidden /> Home
        </button>
        {data && data.path !== data.home && !editing && (
          <div className="flex min-w-0 items-center gap-1">
            {outsideHome && (
              <>
                <span aria-hidden className="mx-1 h-4 border-l border-edge-strong" />
                {data.path !== "/" && <button type="button" aria-label="Mac root folder" className="min-h-9 shrink-0 rounded-lg px-1.5 text-fg-muted hover:bg-hover pointer-coarse:min-h-11" onClick={() => setPath("/")}>/</button>}
              </>
            )}
            {parent && parent !== data.home && parent !== "/" && (
              <>
                <ChevronRight className="size-3 shrink-0 text-fg-faint" aria-hidden />
                <button type="button" className="min-h-9 min-w-0 truncate rounded-lg px-1.5 text-fg-muted hover:bg-hover pointer-coarse:min-h-11" onClick={() => setPath(parent)} title={parent}>
                  {basename(parent)}
                </button>
              </>
            )}
            {data.path !== "/" && <ChevronRight className="size-3 shrink-0 text-fg-faint" aria-hidden />}
            <span className="min-w-0 truncate px-1.5 font-semibold" title={data.path}>{data.path === "/" ? "Mac" : basename(data.path)}</span>
          </div>
        )}
        <div className="ml-auto flex shrink-0 gap-0.5">
          <IconButton type="button" label="Parent folder" disabled={!parent} onClick={() => parent && setPath(parent)}>
            <ArrowUp className="size-4" />
          </IconButton>
          <IconButton type="button" label={hidden ? "Hide hidden folders" : "Show hidden folders"} onClick={() => setHidden((h) => !h)} active={hidden}>
            {hidden ? <EyeOff className="size-4" /> : <Eye className="size-4" />}
          </IconButton>
        </div>
      </div>
      <form
        className="my-2 flex min-h-10 items-center gap-1 rounded-control border border-edge-strong bg-surface px-1.5 focus-within:border-accent focus-within:ring-2 focus-within:ring-accent-soft"
        onSubmit={(e) => {
          e.preventDefault();
          setPath(input || "~");
        }}
      >
        <input
          value={input}
          autoCapitalize="none"
          autoCorrect="off"
          autoComplete="off"
          placeholder="Enter a folder path"
          onChange={(e) => { invalidatePick(); setDraft(e.target.value); }}
          spellCheck={false}
          aria-label="Folder path"
          className="h-10 min-w-0 flex-1 px-1.5 font-mono text-[.82rem] outline-none pointer-coarse:text-base"
        />
        {editing && <IconButton type="submit" label="Browse typed folder" size="sm"><ArrowRight className="size-4" /></IconButton>}
      </form>
      <div ref={listing} tabIndex={-1} role="region" aria-label="Folders" aria-busy={isFetching}
        className="folder-list h-[clamp(9.5rem,37dvh,24rem)] overflow-y-auto rounded-well border border-edge bg-surface outline-none short:h-[32dvh]">
        {editing ? (
          <p className="p-4 text-sm text-fg-muted">Press Enter to see the folders at this path, or choose Use to select it.</p>
        ) : isFetching && !data ? (
          <div className="flex h-full items-center justify-center" role="status">
            <Spinner />
          </div>
        ) : error ? (
          <div className="p-4 text-sm">
            <p className="wrap-anywhere text-danger" role="alert">{error.message}</p>
            <Button className="mt-3" size="sm" loading={isFetching} onClick={() => void refetch()}>Try again</Button>
          </div>
        ) : data && data.entries.length === 0 ? (
          <div className="flex h-full flex-col items-center justify-center gap-2 p-4 text-center text-sm text-fg-muted">
            <FolderOpen className="size-6" aria-hidden />
            <p>No subfolders here. You can use this folder.</p>
          </div>
        ) : (
          <ul className="p-1.5">
            {data?.entries.map((e) => (
              <li key={e.path}>
                <button
                  type="button"
                  onClick={() => setPath(e.path)}
                  title={e.name}
                  className="flex min-h-11 w-full items-center gap-2.5 rounded-control px-3 py-2 text-left text-sm transition-colors hover:bg-hover active:bg-press"
                >
                  {e.isGit ? <FolderGit2 className="size-[19px] shrink-0 text-accent" aria-label="Git repository" /> : <Folder className="size-[19px] shrink-0 fill-accent-soft text-accent" aria-hidden />}
                  <span className="flex-1 truncate whitespace-break-spaces">{e.name}</span>
                  <ChevronRight className="size-4 shrink-0 text-fg-faint" aria-hidden />
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>
      {pickError && <p role="alert" className="pt-2 text-sm wrap-anywhere text-danger">{pickError}</p>}
      <div className="folder-confirm mt-4 flex flex-wrap items-center justify-end gap-2">
        {!remote && (
          <Button variant="ghost" className="mr-auto max-sm:order-last max-sm:w-full" disabled={checking} onClick={finder} loading={finderBusy}>
            <Monitor className="size-4" aria-hidden /> Choose in Finder…
          </Button>
        )}
        <Button variant="secondary" onClick={() => { invalidatePick(); onCancel(); }}>
          Cancel
        </Button>
        <Button variant="primary" disabled={!input.trim() || finderBusy} loading={checking} title={input} onClick={confirm}>
          Use <span className="max-w-[min(30vw,9rem)] truncate whitespace-pre">{currentName}</span>
        </Button>
      </div>
    </>
  );
}

export function TrustDialog({ folder, open, onOpenChange, onTrust, busy }: { folder: string; open: boolean; onOpenChange(o: boolean): void; onTrust(): void; busy?: boolean }) {
  return (
    <Dialog open={open} hideClose={busy} onOpenChange={(next) => { if (!busy) onOpenChange(next); }} title="Trust this folder?">
      <div role="group" aria-label="Folder to trust" tabIndex={0} className="well rounded-well border border-edge p-3.5">
        <div className="flex items-start gap-2">
          <FolderOpen className="mt-0.5 size-5 shrink-0 text-accent" aria-hidden />
          <p className="min-w-0 font-semibold whitespace-break-spaces wrap-anywhere">{basename(folder)}</p>
        </div>
        <p className="mt-1.5 select-all font-mono text-[.79rem] whitespace-break-spaces wrap-anywhere text-fg-muted">{folder}</p>
      </div>
      <div className="mt-4 flex items-start gap-2 text-sm leading-relaxed text-fg-muted">
        <ShieldAlert className="mt-0.5 size-[18px] shrink-0 text-warn" aria-hidden />
        <p>Project settings, hooks and connected tools can run commands on your Mac. Only continue if you know and trust the files in this folder.</p>
      </div>
      <div className="mt-6 flex flex-wrap justify-end gap-2">
        <Button disabled={busy} onClick={() => onOpenChange(false)}>Cancel</Button>
        <Button variant="primary" onClick={onTrust} loading={busy}>
          Trust and start
        </Button>
      </div>
    </Dialog>
  );
}
