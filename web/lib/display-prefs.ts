// Per-device display preferences, kept in localStorage and mirrored as data attributes on <html>
// (data-glass, data-density, data-code-size, data-code-width) that globals.css reads. The inline
// script in app/layout.tsx applies them before first paint, so the first frame is already right.
// No React here: the root layout (a server component) imports the script.

export const DISPLAY_PREFS = {
  /** Glass look: auto follows the system's reduced-transparency and contrast settings. */
  glass: { key: "exui-glass", values: ["auto", "glass", "solid"], fallback: "auto" },
  /** Spacing between transcript rows and inside tool rows. */
  density: { key: "exui-density", values: ["comfortable", "compact"], fallback: "comfortable" },
  /** Code, diff, tool output and terminal text size. */
  codeSize: { key: "exui-code-size", values: ["s", "m", "l", "xl"], fallback: "m" },
  /** Width of code, diffs and tool output: the prose column, wider, or the whole chat. */
  codeWidth: { key: "exui-code-width", values: ["text", "wide", "full"], fallback: "wide" },
} as const;

export type DisplayPref = keyof typeof DISPLAY_PREFS;
export type DisplayPrefValue<P extends DisplayPref> = (typeof DISPLAY_PREFS)[P]["values"][number];

function valid<P extends DisplayPref>(pref: P, value: string | null): value is DisplayPrefValue<P> {
  return (DISPLAY_PREFS[pref].values as readonly string[]).includes(value ?? "");
}

/** The saved value, or the default when nothing (or something unknown) is saved. */
export function displayPref<P extends DisplayPref>(pref: P, saved: string | null): DisplayPrefValue<P> {
  return valid(pref, saved) ? saved : DISPLAY_PREFS[pref].fallback;
}

export function readDisplayPref<P extends DisplayPref>(pref: P): DisplayPrefValue<P> {
  let saved: string | null = null;
  try {
    saved = localStorage.getItem(DISPLAY_PREFS[pref].key);
  } catch {
    /* private mode */
  }
  return displayPref(pref, saved);
}

/** Saves a preference, applies it to <html> and notifies `useStoredValue` readers in this tab. */
export function setDisplayPref<P extends DisplayPref>(pref: P, value: DisplayPrefValue<P>) {
  try {
    localStorage.setItem(DISPLAY_PREFS[pref].key, value);
  } catch {
    /* private mode */
  }
  document.documentElement.dataset[pref] = value;
  window.dispatchEvent(new Event("exui-storage"));
}

/** Re-applies preferences another tab changed. Returns the unsubscribe function. */
export function followDisplayPrefsFromOtherTabs(): () => void {
  const onStorage = (e: StorageEvent) => {
    for (const pref of Object.keys(DISPLAY_PREFS) as DisplayPref[]) {
      if (e.key === DISPLAY_PREFS[pref].key) document.documentElement.dataset[pref] = displayPref(pref, e.newValue);
    }
  };
  window.addEventListener("storage", onStorage);
  return () => window.removeEventListener("storage", onStorage);
}

// [key, allowed values, default] per dataset name, for the pre-paint script.
const SCRIPT_SPEC = Object.fromEntries(
  Object.entries(DISPLAY_PREFS).map(([name, p]) => [name, [p.key, p.values, p.fallback]]),
);

/** Sets every preference attribute before first paint (allowed by the CSP via its hash). */
export const displayPrefsScript = `(function(){var d=document.documentElement.dataset,p=${JSON.stringify(SCRIPT_SPEC)};for(var n in p){var v=null;try{v=localStorage.getItem(p[n][0])}catch(e){}d[n]=p[n][1].indexOf(v)>=0?v:p[n][2]}})()`;
