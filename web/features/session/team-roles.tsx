"use client";

import { useMemo, useState } from "react";
import { Button, Dialog } from "@/components/ui";
import { departments, roleAt, teamRole } from "@/lib/team-roles";

const pageSize = 10;

export function TeamRoles({ selected, limit, apply }: {
  selected: string[];
  limit: number;
  apply(ids: string[]): void;
}) {
  const [open, setOpen] = useState(false);
  return (
    <div className="space-y-2">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span>{selected.length ? `${selected.length} required ${selected.length === 1 ? "role" : "roles"}` : "Roles chosen by the lead"}</span>
        <Button type="button" size="sm" className="min-h-9" onClick={() => setOpen(true)}>Role directory</Button>
      </div>
      {selected.length > 0 && (
        <ul className="space-y-1">
          {selected.map((id) => {
            const role = teamRole(id);
            return (
              <li key={id}>
                <button type="button" aria-label={`Remove role ${id}`} onClick={() => apply(selected.filter((r) => r !== id))}
                  className="flex min-h-9 w-full items-center justify-between gap-2 rounded-control bg-accent-soft px-2 py-1 text-left text-[12px] text-accent hover:bg-hover">
                  <span>{id} · {role?.department} · {role?.title} · {role?.subject}</span><span>Remove</span>
                </button>
              </li>
            );
          })}
        </ul>
      )}
      {open && <Directory initial={selected} limit={limit} close={() => setOpen(false)} apply={apply} />}
    </div>
  );
}

function Directory({ initial, limit, close, apply }: {
  initial: string[]; limit: number; close(): void; apply(ids: string[]): void;
}) {
  const [selected, setSelected] = useState(initial);
  const [size, setSize] = useState(initial.some((id) => Number(id.slice(1)) > 100) ? 1000 : 100);
  const [department, setDepartment] = useState("");
  const [filter, setFilter] = useState("");
  const [page, setPage] = useState(0);
  const result = useMemo(() => {
    const term = filter.trim().toLowerCase();
    return Array.from({ length: size }, (_, i) => roleAt(i)).filter((r) =>
      (!department || department === r.department) && [r.id, r.department, r.title, r.subject, r.duty].join(" ").toLowerCase().includes(term));
  }, [size, department, filter]);
  const pages = Math.ceil(result.length / pageSize);
  const start = page * pageSize;
  const remove = (id: string) => setSelected(selected.filter((r) => r !== id));

  return (
    <Dialog open nested onOpenChange={(v) => { if (!v) close(); }} title="Role directory" className="sm:max-w-2xl"
      description="Each role uses one specialist slot. You can look through the directory without starting work."
      footer={
        <div className="flex flex-wrap items-center justify-end gap-2">
          <span className="mr-auto text-xs tabular-nums text-fg-muted" role="status">{selected.length} of {limit} selected</span>
          <Button type="button" variant="ghost" onClick={close}>Cancel</Button>
          <Button type="button" variant="primary" onClick={() => { apply(selected); close(); }}>{selected.length ? "Use selected roles" : "Let lead choose"}</Button>
        </div>
      }>
      <div className="space-y-3 pt-1 text-[13px]">
        <div className="grid gap-2 sm:grid-cols-[auto_auto_1fr]">
          <select aria-label="Directory size" className="well min-h-10 rounded-control border border-edge px-2"
            value={size} onChange={(e) => { setSize(Number(e.target.value)); setPage(0); }}>
            <option value={100}>100 roles</option><option value={1000}>1,000 roles</option>
          </select>
          <select aria-label="Department" value={department} onChange={(e) => { setDepartment(e.target.value); setPage(0); }}
            className="well min-h-10 rounded-control border border-edge px-2">
            <option value="">All departments</option>
            {departments.map((d) => <option key={d}>{d}</option>)}
          </select>
          <input type="search" value={filter} aria-label="Find a role" placeholder="Role, subject or ID" onChange={(e) => { setFilter(e.target.value); setPage(0); }}
            className="well min-h-10 min-w-0 rounded-control border border-edge px-3" />
        </div>
        <div className="flex flex-wrap items-center gap-1 text-[12px] empty:hidden">
          {selected.map((id) => <button key={id} type="button" aria-label={`Remove ${id}`} className="min-h-8 rounded-control bg-accent-soft px-2 text-accent hover:bg-hover"
            onClick={() => remove(id)}>{id} ×</button>)}
        </div>
        <div className="max-h-[42dvh] space-y-1 overflow-y-auto rounded-well border border-edge p-1" key={`${page}/${size}/${department}/${filter}`}>
          {result.slice(start, start + pageSize).map((r) => {
            const chosen = selected.includes(r.id);
            return (
              <label key={r.id} className="flex min-h-12 cursor-pointer items-center gap-3 rounded-control px-2 py-1.5 hover:bg-hover has-checked:bg-accent-soft has-disabled:cursor-default">
                <input type="checkbox" checked={chosen} disabled={!chosen && selected.length >= limit} className="size-4 shrink-0 accent-accent"
                  onChange={() => chosen ? remove(r.id) : setSelected([...selected, r.id])} />
                <span>
                  <span className="font-medium">{r.department} · {r.title}</span> <span className="text-[11px] text-fg-muted">{r.id}</span>
                  <span className="block text-[12px] text-fg-muted">{r.duty} from the perspective of {r.department.toLowerCase()}.</span>
                </span>
              </label>
            );
          })}
          {!result.length && <p className="p-3 text-fg-muted">No matching roles. Try another subject or department.</p>}
        </div>
        <div className="flex flex-wrap items-center justify-between gap-2">
          <p className="text-[12px] tabular-nums text-fg-muted" role="status">{result.length ? `${start + 1}–${Math.min(start + pageSize, result.length)} of ${result.length.toLocaleString()}` : "No results"}</p>
          <div className="flex gap-2">
            <Button type="button" size="sm" className="min-h-9" onClick={() => setPage(page - 1)} disabled={!page}>Previous</Button>
            <Button type="button" size="sm" className="min-h-9" onClick={() => setPage(page + 1)} disabled={page + 1 >= pages}>Next</Button>
          </div>
        </div>
      </div>
    </Dialog>
  );
}
