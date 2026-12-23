import type { ModelInfo } from "@/lib/control/queries";

export function modelFor(models: ModelInfo[], choice?: string | null) {
  return choice && choice !== "default"
    ? models.find((m) => m.value === choice || m.resolvedModel === choice)
    : models.find((m) => m.isDefault);
}

/** Keep provider order, including levels added in future versions of Codex. */
export function effortsFor(model?: ModelInfo) {
  const options = [{ value: "", label: "Default" }];
  if (model?.supportsEffort === false || !Array.isArray(model?.supportedEffortLevels)) return options;
  for (const value of new Set(model.supportedEffortLevels)) {
    if (typeof value !== "string" || !/^[a-z][a-z0-9_-]{0,63}$/.test(value)) continue;
    const label = value === "xhigh" ? "Extra high" : value.charAt(0).toUpperCase() + value.slice(1).replace(/[_-]/g, " ");
    options.push({ value, label });
  }
  return options;
}

export function windowLabel(key: string, minutes?: number | null) {
  if (!minutes) return key === "primary" ? "Primary limit" : key === "secondary" ? "Secondary limit" : key;
  if (minutes % 1440 === 0) return `${minutes / 1440}-day limit`;
  if (minutes % 60 === 0) return `${minutes / 60}-hour limit`;
  return `${minutes}-minute limit`;
}
