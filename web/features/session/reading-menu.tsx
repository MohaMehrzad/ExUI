"use client";

import { Type } from "lucide-react";
import { IconButton, Menu } from "@/components/ui";
import { setDisplayPref, type DisplayPrefValue } from "@/lib/display-prefs";
import { CODE_SIZES, CODE_WIDTHS, DENSITIES } from "@/lib/reading-options";
import { useDisplayPref } from "@/lib/use-display-pref";

/** Code size, code width and spacing, from the session header (also in Appearance). */
export function ReadingMenu({ className }: { className?: string }) {
  const codeSize = useDisplayPref("codeSize");
  const codeWidth = useDisplayPref("codeWidth");
  const density = useDisplayPref("density");
  return (
    <Menu.Root>
      <Menu.Trigger asChild>
        <IconButton label="Reading settings" className={className}>
          <Type className="size-4" />
        </IconButton>
      </Menu.Trigger>
      <Menu.Content>
        <Menu.Label>Code size</Menu.Label>
        <Menu.RadioGroup value={codeSize} onValueChange={(v) => setDisplayPref("codeSize", v as DisplayPrefValue<"codeSize">)}>
          {CODE_SIZES.map((o) => (
            <Menu.RadioItem key={o.value} value={o.value}>
              {o.label}
            </Menu.RadioItem>
          ))}
        </Menu.RadioGroup>
        <Menu.Separator />
        <Menu.Label>Code width</Menu.Label>
        <Menu.RadioGroup value={codeWidth} onValueChange={(v) => setDisplayPref("codeWidth", v as DisplayPrefValue<"codeWidth">)}>
          {CODE_WIDTHS.map((o) => (
            <Menu.RadioItem key={o.value} value={o.value}>
              {o.label}
            </Menu.RadioItem>
          ))}
        </Menu.RadioGroup>
        <Menu.Separator />
        <Menu.Label>Spacing</Menu.Label>
        <Menu.RadioGroup value={density} onValueChange={(v) => setDisplayPref("density", v as DisplayPrefValue<"density">)}>
          {DENSITIES.map((o) => (
            <Menu.RadioItem key={o.value} value={o.value}>
              {o.label}
            </Menu.RadioItem>
          ))}
        </Menu.RadioGroup>
      </Menu.Content>
    </Menu.Root>
  );
}
