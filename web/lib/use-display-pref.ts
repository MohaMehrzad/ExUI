"use client";

import { useSyncExternalStore } from "react";
import { DISPLAY_PREFS, readDisplayPref, type DisplayPref, type DisplayPrefValue } from "@/lib/display-prefs";

function subscribe(update: () => void) {
  window.addEventListener("exui-storage", update);
  return () => window.removeEventListener("exui-storage", update);
}

export function useDisplayPref<P extends DisplayPref>(pref: P): DisplayPrefValue<P> {
  return useSyncExternalStore(subscribe, () => readDisplayPref(pref), () => DISPLAY_PREFS[pref].fallback);
}
