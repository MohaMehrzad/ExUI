"use client";

// Shared plumbing for settings forms: read the effective value, show where it comes from, write
// to the chosen file, reset to the inherited value.

import { useState } from "react";
import { Segmented, SourceChip, Notice } from "@/components/control/kit";
import { effectiveSettings, settingSource, settingsFile, useSettings, useSettingsSave, type CliSettings } from "@/lib/control/queries";
import type { PatchOp, Scope } from "@/lib/types";
import { Users } from "lucide-react";

export const SCOPE_SOURCE: Record<Scope, string> = {
  user: "userSettings",
  project: "projectSettings",
  local: "localSettings",
  managed: "policySettings",
};

export function pointer(path: readonly string[]): string {
  return "/" + path.map((p) => p.replace(/~/g, "~0").replace(/\//g, "~1")).join("/");
}

export function getPath(obj: unknown, path: readonly string[]): unknown {
  let cur = obj;
  for (const p of path) {
    if (!cur || typeof cur !== "object") return undefined;
    cur = (cur as Record<string, unknown>)[p];
  }
  return cur;
}

/** Which file a form writes to: "All projects" → user; a project → the project file or global defaults. */
export function useWriteTarget(project: string | null): [Scope, (s: Scope) => void] {
  const [team, setTeam] = useState(true);
  const scope: Scope = project && team ? "project" : "user";
  return [scope, (s) => setTeam(s === "project")];
}

export function WriteTargetPicker({ project, scope, onChange }: { project: string | null; scope: Scope; onChange(s: Scope): void }) {
  if (!project) return null;
  return (
    <div className="mb-5">
      <div className="flex flex-wrap items-center gap-2">
        <span className="text-[12.5px] text-fg-muted">Save changes for</span>
        <Segmented
          label="Save changes for"
          value={scope}
          onChange={onChange}
          options={[
            { value: "user", label: "All projects", title: "~/.codex/config.toml" },
            { value: "project", label: "This project", title: ".codex/config.toml in the project" },
          ]}
        />
      </div>
      {scope === "project" && (
        <Notice tone="accent" icon={<Users />}>
          Changes go to <code className="font-mono text-[12px]">.codex/config.toml</code> in this project. Anyone you share the file with can see these settings.
        </Notice>
      )}
    </div>
  );
}

export interface SettingsEditor {
  isLoading: boolean;
  error: unknown;
  refetch(): void;
  target: Scope;
  setTarget(s: Scope): void;
  /** Effective (merged) value. */
  get<T = unknown>(path: readonly string[]): T | undefined;
  /** Value in the file being edited. */
  own<T = unknown>(path: readonly string[]): T | undefined;
  /** The settings source that provides the effective value. */
  sourceOf(path: readonly string[]): string | null;
  /** Every source that sets the value, lowest precedence first. */
  setBy(path: readonly string[]): string[];
  /** Sets a value, or removes it when it equals the default and nothing else sets it. */
  setOrClear(path: readonly string[], value: unknown, defaultValue: unknown, label: string): void;
  /** Locked by organization policy. */
  locked(path: readonly string[]): boolean;
  /** Chip when the effective value comes from another file. */
  chip(path: readonly string[]): React.ReactNode;
  set(path: readonly string[], value: unknown, label: string): void;
  remove(path: readonly string[], label: string): void;
  ops(ops: PatchOp[], label: string): Promise<unknown>;
  /** Ops on a specific file (e.g. remove a rule from wherever it lives). */
  opsIn(scope: Scope, ops: PatchOp[], label: string, opts?: { noRetry?: boolean }): Promise<unknown>;
  /** The parsed content of one settings file. */
  fileValue(scope: Scope): Record<string, unknown>;
  saving: boolean;
  cliError: string | null;
}

export function useSettingsEditor(project: string | null): SettingsEditor {
  const q = useSettings(project);
  const save = useSettingsSave(project);
  const [target, setTarget] = useWriteTarget(project);
  const eff = effectiveSettings(q.data);
  const ownFile = settingsFile(q.data, target)?.value ?? {};
  const sourceOf = (path: readonly string[]) => settingSource(q.data, [...path]);
  const setBy = (path: readonly string[]) =>
    ((q.data?.cli as CliSettings | undefined)?.sources ?? []).filter((s) => getPath(s.settings, path) !== undefined).map((s) => s.source);
  const locked = (path: readonly string[]) => sourceOf(path) === "policySettings";
  return {
    isLoading: q.isLoading,
    error: q.error,
    refetch: () => void q.refetch(),
    target,
    setTarget,
    get: <T,>(path: readonly string[]) => getPath(eff, path) as T | undefined,
    own: <T,>(path: readonly string[]) => getPath(ownFile, path) as T | undefined,
    sourceOf,
    setBy,
    setOrClear: (path, value, defaultValue, label) => {
      const others = setBy(path).filter((s) => s !== SCOPE_SOURCE[target]);
      if (value === defaultValue && others.length === 0) save.mutate({ scope: target, ops: [{ op: "remove", path: pointer(path) }], opts: { label } });
      else save.mutate({ scope: target, ops: [{ op: "set", path: pointer(path), value }], opts: { label } });
    },
    locked,
    chip: (path) => {
      const src = sourceOf(path);
      return src && src !== SCOPE_SOURCE[target] ? <SourceChip source={src} /> : null;
    },
    set: (path, value, label) => save.mutate({ scope: target, ops: [{ op: "set", path: pointer(path), value }], opts: { label } }),
    remove: (path, label) => save.mutate({ scope: target, ops: [{ op: "remove", path: pointer(path) }], opts: { label } }),
    ops: (ops, label) => save.mutateAsync({ scope: target, ops, opts: { label } }),
    opsIn: (scope, ops, label, opts) => save.mutateAsync({ scope, ops, opts: { label, ...opts } }).catch(() => undefined),
    fileValue: (scope) => (settingsFile(q.data, scope)?.value as Record<string, unknown> | null) ?? {},
    saving: save.isPending,
    cliError: q.data?.cliError ?? null,
  };
}

/** "Reset" link shown when the edited file sets a value that could be inherited instead. */
export function ResetLink({ editor, path, label }: { editor: SettingsEditor; path: readonly string[]; label: string }) {
  if (editor.own(path) === undefined) return null;
  return (
    <button type="button" onClick={() => editor.remove(path, `${label} reset`)} className="text-[12px] text-fg-faint underline-offset-2 hover:text-fg hover:underline">
      Reset
    </button>
  );
}

/** Local editable copy of `source` that resets whenever `source` changes (React's recommended
 *  render-time pattern, instead of an effect). */
export function useSyncedState<T>(source: T): [T, (v: T) => void] {
  const [state, setState] = useState(source);
  const [prev, setPrev] = useState(source);
  if (!Object.is(source, prev)) {
    setPrev(source);
    setState(source);
  }
  return [state, setState];
}
