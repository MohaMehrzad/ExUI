"use client";

import { diffLines } from "diff";
import { useMemo } from "react";

interface Row {
  kind: "add" | "del" | "ctx" | "gap";
  text: string;
}

const CONTEXT = 3;

export { diffStats } from "@/lib/diff-stats";

function buildRows(oldText: string, newText: string): Row[] {
  const rows: Row[] = [];
  const parts = diffLines(oldText, newText);
  parts.forEach((part, idx) => {
    const lines = part.value.replace(/\n$/, "").split("\n");
    if (part.added || part.removed) {
      for (const l of lines) rows.push({ kind: part.added ? "add" : "del", text: l });
      return;
    }
    // Unchanged run: keep a little context around changes, fold the rest.
    const first = idx === 0;
    const last = idx === parts.length - 1;
    if (lines.length <= CONTEXT * 2 + 1 || (first && last)) {
      for (const l of lines) rows.push({ kind: "ctx", text: l });
      return;
    }
    const head = first ? [] : lines.slice(0, CONTEXT);
    const tail = last ? [] : lines.slice(-CONTEXT);
    for (const l of head) rows.push({ kind: "ctx", text: l });
    rows.push({ kind: "gap", text: `${lines.length - head.length - tail.length} unchanged lines` });
    for (const l of tail) rows.push({ kind: "ctx", text: l });
  });
  return rows;
}

export function DiffView({ oldText, newText, maxHeight = 360 }: { oldText: string; newText: string; maxHeight?: number }) {
  const rows = useMemo(() => buildRows(oldText, newText), [oldText, newText]);
  return (
    <div className="well code-text overflow-auto rounded-control border border-well-edge" style={{ maxHeight }}>
      <div className="min-w-fit py-1">
        {rows.map((r, i) =>
          r.kind === "gap" ? (
            <div key={i} className="select-none px-3 py-0.5 text-[11px] text-fg-faint">
              ⋯ {r.text}
            </div>
          ) : (
            <div
              key={i}
              className="flex whitespace-pre pr-4"
              style={{ background: r.kind === "add" ? "var(--diff-add)" : r.kind === "del" ? "var(--diff-del)" : undefined }}
            >
              <span className="w-6 shrink-0 select-none text-center text-fg-faint" aria-hidden>
                {r.kind === "add" ? "+" : r.kind === "del" ? "−" : " "}
              </span>
              <span className={r.kind === "ctx" ? "text-fg-muted" : "text-fg"}>{r.text || " "}</span>
            </div>
          ),
        )}
      </div>
    </div>
  );
}
