"use client";

import { WandSparkles } from "lucide-react";
import { PageHeader } from "@/components/control/kit";
import { ResourceSection } from "@/features/control/files";
import { SKILL } from "@/features/control/kinds";
import { useControlNav } from "@/features/control/nav";
import type { SectionProps } from "@/features/control/shell";

export default function Skills({ project }: SectionProps) {
  const { params } = useControlNav();
  return (
    <>
      {!params.get("item") && <PageHeader title="Skills" description="Type $ followed by a skill name to use it in a task. Codex can also choose relevant skills as it works." />}
      <ResourceSection config={SKILL} project={project} title="Skills" emptyIcon={<WandSparkles />} emptyText="Save a workflow you repeat, like a release checklist or your team’s testing process." />
    </>
  );
}
