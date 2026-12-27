"use client";

import { ErrorBox, Notice, PageHeader, Row, Section, Segmented, Select, SkeletonRows, TextArea } from "@/components/control/kit";
import { Button } from "@/components/ui";
import { effortsFor, modelFor } from "@/lib/codex";
import { useModels } from "@/lib/control/queries";
import { useControlDraft } from "@/lib/control/draft";
import { useSettingsEditor, WriteTargetPicker, type SettingsEditor } from "@/features/control/common";
import type { SectionProps } from "@/features/control/shell";

function activeValue(ed: SettingsEditor, value: string | undefined) {
  return value ? `${ed.project ? "This project" : "Codex"} currently uses ${value}.` : "";
}

function ModelSettings({ ed, project }: { ed: SettingsEditor; project: string | null }) {
  const { data, isLoading, error, refetch } = useModels(ed.target === "project" ? project : null);
  const current = ed.own<string>(["model"]) ?? "";
  const effective = ed.get<string>(["model"]);
  const list = (data?.models ?? []).filter((m) => m.value && m.value !== "default");
  const selected = modelFor(list, current || (ed.target === "project" && effective) || data?.configuredModel);
  const effort = ed.own<string>(["model_reasoning_effort"]) ?? "";
  const effectiveEffort = ed.get<string>(["model_reasoning_effort"]);
  const levels = effortsFor(selected);
  const modelNote = effective && effective !== current
    ? activeValue(ed, modelFor(list, effective)?.displayName ?? effective) : "";
  const effortNote = effectiveEffort && effectiveEffort !== effort
    ? activeValue(ed, levels.find((item) => item.value === effectiveEffort)?.label ?? effectiveEffort) : "";
  return (
    <Section title="Model">
      {error && <ErrorBox error={error} retry={() => refetch()} />}
      <Row title="Default model" description={modelNote || selected?.description || "You can also choose a different model when you start a chat."}
        source={ed.chip(["model"])} htmlFor="set-model">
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
            <option value="">{ed.target === "project" ? "Inherit default" : "Codex default"}</option>
            {list.map((m) => <option key={m.value} value={m.value}>{m.displayName}</option>)}
            {current && !list.some((m) => m.value === current) && <option value={current}>{current}</option>}
          </Select>
        )}
      </Row>
      {levels.length > 1 && (
        <Row stack={levels.length > 5} title="Effort" description={effortNote || "Higher reasoning effort can use more time and more of your plan."} source={ed.chip(["model_reasoning_effort"])}>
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
  const draft = useControlDraft(JSON.stringify(["instructions", ed.project, ed.target, ed.targetFile?.path]), own, ed.targetFile?.hash ?? "");
  const { value: text, set: setText } = draft;
  const save = () => draft.save((value, hash) => ed.ops(
    [value.trim() ? { op: "set", path: "/developer_instructions", value } : { op: "remove", path: "/developer_instructions" }],
    value.trim() ? "Instructions saved" : "Instructions reset", hash,
  )).catch(() => { /* The mutation reports failures. */ });
  return (
    <Row title="Developer instructions" description="Set response style, language or other instructions for this scope. Clear this field to inherit the next available value." source={ed.chip(path)} stack>
      <TextArea aria-label="Developer instructions" value={text} onChange={(e) => setText(e.target.value)} disabled={ed.locked(path)} rows={4} />
      {draft.changed && (
        <div className="mt-2 space-y-2 text-sm">
          {own === draft.original ? (
            <p>Other settings changed. You can keep your draft and those updates.</p>
          ) : (
            <>
              <p role="alert">Someone edited the same instructions. Review the saved text before choosing which to keep.</p>
              <TextArea aria-label="Currently saved instructions" value={own} placeholder="Cleared" readOnly rows={4} />
            </>
          )}
          <Button size="sm" disabled={ed.saving || ed.locked(path)} onClick={() => draft.rebase(text)}>
            {own === draft.original ? "Keep both changes" : "Keep my draft for review"}
          </Button>
        </div>
      )}
      {draft.dirty && (
        <div className="mt-2 flex gap-2">
          <Button size="sm" variant="primary" loading={draft.saving} disabled={draft.changed || ed.locked(path)} onClick={save}>Save instructions</Button>
          <Button size="sm" variant="ghost" disabled={draft.saving} onClick={draft.discard}>Discard</Button>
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
  const value = ed.own(path);
  const current = typeof value === "string" ? value : value == null ? "" : "custom";
  const effective = ed.get(path);
  const note = effective != null && effective !== value
    ? activeValue(ed, typeof effective === "string" && Object.hasOwn(choices, effective) ? choices[effective] : "a custom setting")
    : "";
  return (
    <Row title={label} description={[description, note].filter(Boolean).join(" ")} source={ed.chip(path)} htmlFor={name}>
      <Select id={name} value={current} disabled={ed.locked(path) || ed.saving} onChange={(e) => e.target.value ? ed.set(path, e.target.value, `${label} saved`) : ed.remove(path, `${label} reset`)} className="sm:w-52">
        <option value="">{ed.target === "project" ? "Inherit default" : "Use default"}</option>
        {Object.entries(choices).map(([key, title]) => <option key={key} value={key}>{title}</option>)}
        {current && !Object.hasOwn(choices, current) && <option disabled value={current}>{current}</option>}
      </Select>
    </Row>
  );
}
