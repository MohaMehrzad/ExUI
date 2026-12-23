"use client";

import { ErrorBox, Notice, PageHeader, Row, Section, Segmented, Select, SkeletonRows, TextArea } from "@/components/control/kit";
import { Button } from "@/components/ui";
import { effortsFor, modelFor } from "@/lib/codex";
import { useModels } from "@/lib/control/queries";
import { useSettingsEditor, useSyncedState, WriteTargetPicker, type SettingsEditor } from "@/features/control/common";
import type { SectionProps } from "@/features/control/shell";

function ModelSettings({ ed, project }: { ed: SettingsEditor; project: string | null }) {
  const { data, isLoading, error, refetch } = useModels(project);
  const current = ed.get<string>(["model"]) ?? "";
  const list = (data?.models ?? []).filter((m) => m.value && m.value !== "default");
  const selected = modelFor(list, current || data?.configuredModel);
  const effort = ed.get<string>(["model_reasoning_effort"]) ?? "";
  const levels = effortsFor(selected);
  return (
    <Section title="Model">
      {error && <ErrorBox error={error} retry={() => refetch()} />}
      <Row title="Default model" description={selected?.description ?? "Choose a model here or override it when you start a chat."} source={ed.chip(["model"])} htmlFor="set-model">
        {isLoading ? <SkeletonRows rows={1} /> : (
          <Select
            id="set-model"
            value={current}
            disabled={ed.locked(["model"]) || ed.saving}
            onChange={(e) => {
              const model = e.target.value;
              const inherited = ed.target === "project" ? ed.fileValue("user").model : null;
              const next = modelFor(list, model || (typeof inherited === "string" ? inherited : null));
              const ownEffort = ed.own<string>(["model_reasoning_effort"]);
              if (next && ownEffort && !ed.locked(["model_reasoning_effort"]) && !effortsFor(next).some((level) => level.value === ownEffort)) {
                void ed.ops([
                  model ? { op: "set", path: "/model", value: model } : { op: "remove", path: "/model" },
                  { op: "remove", path: "/model_reasoning_effort" },
                ], "Model changed and effort reset").catch(() => {});
              } else if (model) ed.set(["model"], model, "Model changed");
              else ed.remove(["model"], "Model reset");
            }}
            className="sm:w-64"
          >
            <option value="">Codex default</option>
            {list.map((m) => <option key={m.value} value={m.value}>{m.displayName}</option>)}
            {current && !list.some((m) => m.value === current) && <option value={current}>{current}</option>}
          </Select>
        )}
      </Row>
      {levels.length > 1 && (
        <Row stack={levels.length > 5} title="Effort" description="Higher reasoning effort can use more time and more of your plan." source={ed.chip(["model_reasoning_effort"])}>
          {isLoading ? <SkeletonRows rows={1} /> : (
            <Segmented
              label="Effort"
              value={effort}
              disabled={ed.locked(["model_reasoning_effort"]) || ed.saving}
              onChange={(v) => v ? ed.set(["model_reasoning_effort"], v, `Effort set to ${v}`) : ed.remove(["model_reasoning_effort"], "Effort reset")}
              options={levels}
            />
          )}
        </Row>
      )}
    </Section>
  );
}

function Instructions({ ed }: { ed: SettingsEditor }) {
  const path = ["developer_instructions"];
  const own = ed.own<string>(path) ?? "";
  const [text, setText] = useSyncedState(own);
  return (
    <Row title="Developer instructions" description="Set response style, language or other instructions for this scope. Clear this field to inherit the next available value." source={ed.chip(path)} stack>
      <TextArea aria-label="Developer instructions" value={text} onChange={(e) => setText(e.target.value)} disabled={ed.locked(path)} rows={4} />
      {text !== own && (
        <div className="mt-2 flex gap-2">
          <Button size="sm" variant="primary" loading={ed.saving} onClick={() => text.trim() ? ed.set(path, text, "Instructions saved") : ed.remove(path, "Instructions reset")}>Save instructions</Button>
          <Button size="sm" variant="ghost" onClick={() => setText(own)}>Discard</Button>
        </div>
      )}
    </Row>
  );
}

export default function Models({ project }: SectionProps) {
  const ed = useSettingsEditor(project);
  return (
    <>
      <PageHeader title="Model & behavior" description="Codex loads these defaults when you start a session. Model support varies." />
      <WriteTargetPicker project={project} scope={ed.target} onChange={ed.setTarget} />
      {ed.cliError && <Notice tone="warn">Showing your settings files. {ed.cliError}</Notice>}
      {ed.error ? <ErrorBox error={ed.error} retry={ed.refetch} /> : ed.isLoading ? <SkeletonRows rows={6} /> : (
        <>
          <ModelSettings ed={ed} project={project} />
          <Section title="Responses">
            <SettingSelect ed={ed} name="model_verbosity" label="Answer length" choices={{low: "Short", medium: "Medium", high: "Detailed"}} />
            <SettingSelect ed={ed} name="model_reasoning_summary" label="Reasoning summaries" choices={{auto: "Automatic", concise: "Concise", detailed: "Detailed", none: "Off"}} />
            <SettingSelect ed={ed} name="web_search" label="Web search" choices={{disabled: "Off", cached: "Cached", live: "Live"}} />
            <Instructions ed={ed} key={ed.target} />
          </Section>
        </>
      )}
    </>
  );
}

export function SettingSelect({ ed, name, label, choices, description }: { ed: SettingsEditor; name: string; label: string; choices: Record<string, string>; description?: string }) {
  const path = [name];
  const value = ed.get(path);
  const current = typeof value === "string" ? value : value ? "custom" : "";
  return (
    <Row title={label} description={description} source={ed.chip(path)} htmlFor={name}>
      <Select id={name} value={current} disabled={ed.locked(path) || ed.saving} onChange={(e) => e.target.value ? ed.set(path, e.target.value, `${label} saved`) : ed.remove(path, `${label} reset`)} className="sm:w-52">
        <option value="">Use default</option>
        {Object.entries(choices).map(([key, title]) => <option key={key} value={key}>{title}</option>)}
        {current && !(current in choices) && <option disabled value={current}>{current}</option>}
      </Select>
    </Row>
  );
}
