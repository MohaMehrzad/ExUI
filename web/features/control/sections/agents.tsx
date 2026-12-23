"use client";

import { Bot, Plus } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/ui";
import { PageHeader } from "@/components/control/kit";
import { useCliInfo, useResources } from "@/lib/control/queries";
import { ResourceSection } from "@/features/control/files";
import { AGENT } from "@/features/control/kinds";
import { TeamPicker } from "@/features/session/agent-team";
import { useTeamSettings } from "@/lib/agent-team";
import { useCan } from "@/lib/store";
import { useControlNav } from "@/features/control/nav";
import type { SectionProps } from "@/features/control/shell";

interface CliAgent {
  name: string;
  description?: string;
}

export default function Agents({ project }: SectionProps) {
  const { team, selectTeam } = useTeamSettings();
  const chat = useCan("chat");
  const mode = useCan("session_mode");
  const { params } = useControlNav();
  const { data: info } = useCliInfo(project);
  const { data: files } = useResources("agent", project);
  // The CLI lists every agent it knows; ones without a file here are built in.
  const fileNames = new Set((files?.items ?? []).map((i) => i.name));
  const builtIn = ((info?.agents as CliAgent[] | undefined) ?? []).filter((a) => !fileNames.has(a.name));
  const [creating, setCreating] = useState(false);
  return (
    <>
      {!params.get("item") && (
        <PageHeader
          title="Agents"
          description="Set up a Neon or Astra team with GPT, Gemini and Claude specialists, or create individual Codex subagents."
          actions={
            <div className="flex flex-wrap items-center gap-2">
              {chat && mode && <TeamPicker scope="control" project={project} team={team} selectTeam={selectTeam} />}
              <Button variant="primary" size="sm" onClick={() => setCreating(true)}>
                <Plus className="size-3.5" aria-hidden /> New agent
              </Button>
            </div>
          }
        />
      )}
      <ResourceSection
        config={AGENT}
        project={project}
        title="Agents"
        extraGroups={[{ label: "Built in", items: builtIn }]}
        creating={creating}
        onCreatingChange={setCreating}
        emptyIcon={<Bot />}
        emptyText="Create an agent for work you hand off often, like reviewing code or writing tests."
      />
    </>
  );
}
