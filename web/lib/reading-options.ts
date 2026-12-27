// Labels for the display preferences (lib/display-prefs.ts), shared by Appearance and the
// session header's reading menu.

import type { DisplayPrefValue } from "@/lib/display-prefs";

export const CODE_SIZES: { value: DisplayPrefValue<"codeSize">; label: string }[] = [
  { value: "s", label: "Small" },
  { value: "m", label: "Medium" },
  { value: "l", label: "Large" },
  { value: "xl", label: "Extra large" },
];

export const CODE_WIDTHS: { value: DisplayPrefValue<"codeWidth">; label: string; title: string }[] = [
  { value: "text", label: "Like text", title: "Code is as wide as the text around it" },
  { value: "wide", label: "Wider", title: "Code, diffs and tool output get more room than text" },
  { value: "full", label: "Full width", title: "Code uses the whole width of the chat" },
];

export const DENSITIES: { value: DisplayPrefValue<"density">; label: string }[] = [
  { value: "comfortable", label: "Comfortable" },
  { value: "compact", label: "Compact" },
];

export const GLASS: { value: DisplayPrefValue<"glass">; label: string; title: string }[] = [
  { value: "auto", label: "Auto", title: "Soft glass with clear edges, following your device’s transparency preference" },
  { value: "glass", label: "Liquid", title: "Clear glass that bends the background" },
  { value: "frosted", label: "Frosted", title: "Soften details behind the controls" },
  { value: "solid", label: "Solid", title: "Opaque surfaces with no glass effects" },
];
