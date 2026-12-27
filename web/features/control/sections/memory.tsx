"use client";

import { BookOpen, FileText } from "lucide-react";
import { Badge, ErrorBox, ListRow, PageHeader, Section, SkeletonRows } from "@/components/control/kit";
import { useResources } from "@/lib/control/queries";
import { timeAgo } from "@/lib/format";
import { ResourceEditor, ResourceSection } from "@/features/control/files";
import { AUTO_MEMORY, MEMORY } from "@/features/control/kinds";
import { useControlNav } from "@/features/control/nav";
import type { SectionProps } from "@/features/control/shell";

function configFor(path: string) {
  if (/\/AGENTS(\.override)?\.md$/.test(path)) return MEMORY;
  return AUTO_MEMORY;
}

function InstructionFiles({ project }: { project: string | null }) {
  const { go } = useControlNav();
  const { data, isLoading, error, refetch } = useResources("memory", project);
  return (
    <Section title="Instructions" description="Codex reads these files at the start of every session, from the most general to the most specific." flush>
      {error ? (
        <div className="p-4">
          <ErrorBox error={error} retry={() => refetch()} />
        </div>
      ) : isLoading ? (
        <SkeletonRows rows={3} />
      ) : (
        (data?.items ?? []).map((f) => (
          <ListRow
            key={f.path}
            leading={<FileText className="size-4 text-fg-faint" aria-hidden />}
            title={f.name}
            description={
              <>
                {f.description}
                <span className="block truncate font-mono text-[11.5px] text-fg-faint">{f.path.replace(/^\/Users\/[^/]+/, "~")}</span>
              </>
            }
            meta={f.exists ? (f.modifiedMs ? <Badge>edited {timeAgo(f.modifiedMs)}</Badge> : null) : <Badge>not created</Badge>}
            onClick={() => go("memory", { extra: { item: f.path } })}
          />
        ))
      )}
      {!project && !isLoading && (
        <p className="border-t border-line px-4 py-2.5 text-[12px] text-fg-faint">Choose a project under “Applies to” to see its own instruction files.</p>
      )}
    </Section>
  );
}

export default function Memory({ project }: SectionProps) {
  const { params, go } = useControlNav();
  const item = params.get("item");
  if (item) return <ResourceEditor key={item} project={project} config={configFor(item)} path={item} onBack={() => go("memory", { extra: {} })} />;
  return (
    <>
      <PageHeader title="Memory" description="Codex reads AGENTS.md instructions from your home configuration and your trusted projects." />
      <InstructionFiles project={project} />
      <div className="mt-8" />
      <ResourceSection config={AUTO_MEMORY} project={project} title="Memories" heading="Saved memories" description="Read the notes Codex has saved for future sessions." emptyIcon={<BookOpen />} emptyText="Codex has not saved any notes here." />
    </>
  );
}
