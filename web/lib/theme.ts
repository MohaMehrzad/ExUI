import { setDisplayPref, type DisplayPrefValue } from "@/lib/display-prefs";

export type Theme = DisplayPrefValue<"themeChoice">;

export function setTheme(theme: Theme) {
  setDisplayPref("themeChoice", theme);
}
