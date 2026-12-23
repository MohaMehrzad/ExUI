"use client";

import { useStoredValue } from "@/lib/client-values";
import { DISPLAY_PREFS, displayPref, type DisplayPref, type DisplayPrefValue } from "@/lib/display-prefs";

/** The current value of a display preference; re-renders when it changes in this or another tab. */
export function useDisplayPref<P extends DisplayPref>(pref: P): DisplayPrefValue<P> {
  return displayPref(pref, useStoredValue(DISPLAY_PREFS[pref].key));
}
