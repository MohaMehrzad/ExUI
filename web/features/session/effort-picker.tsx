"use client";

import { ChevronDown } from "lucide-react";
import { Menu } from "@/components/ui";
import { effortsFor } from "@/lib/codex";
import type { ModelInfo } from "@/lib/types";

interface EffortPickerProps {
  model?: ModelInfo;
  effort: string | null;
  disabled?: boolean;
  allowed?: string[];
  onChange(effort: string | null): void;
}

export function EffortPicker({ model, effort, disabled, allowed, onChange }: EffortPickerProps) {
  const efforts = effortsFor(model).filter((e) => !allowed || allowed.includes(e.value));
  if (!model || !efforts.length || (!allowed && efforts.length === 1)) return null;
  const selected = efforts.find((option) => option.value === effort);
  return (
    <Menu.Root>
      <Menu.Trigger asChild disabled={disabled}>
        <button
          type="button"
          className="compose-chip effort-chip" title="How much reasoning the model uses"
          aria-label={`Reasoning effort: ${selected?.value || "default"}`}
        >
          {selected?.label ?? "Effort"}
          <ChevronDown className="size-3 opacity-60" />
        </button>
      </Menu.Trigger>
      <Menu.Content align="start">
        <Menu.Label>Reasoning effort</Menu.Label>
        <p className="max-w-60 px-2.5 pb-2 text-xs leading-relaxed text-fg-muted">More effort can help with complex tasks. It can also take longer and use more of your allowance.</p>
        {efforts.map(({ value, label }) => (
          <Menu.Item key={value} disabled={disabled} onSelect={() => onChange(value || null)} hint={value === (selected?.value ?? "") ? "✓" : undefined}>
            {label}
          </Menu.Item>
        ))}
      </Menu.Content>
    </Menu.Root>
  );
}
