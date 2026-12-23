"use client";

// Browser-only values read without hydration mismatches: the static HTML renders the server
// snapshot, the browser then switches to the real value.

import { useSyncExternalStore } from "react";

const noop = () => () => {};

function subscribeStorage(cb: () => void) {
  window.addEventListener("storage", cb);
  window.addEventListener("exui-storage", cb);
  return () => {
    window.removeEventListener("storage", cb);
    window.removeEventListener("exui-storage", cb);
  };
}

export function readStorage(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

/** Writes localStorage and notifies `useStoredValue` readers in this tab. */
export function writeStorage(key: string, value: string) {
  try {
    localStorage.setItem(key, value);
  } catch {
    /* private mode */
  }
  window.dispatchEvent(new Event("exui-storage"));
}

export function useStoredValue(key: string): string | null {
  return useSyncExternalStore(subscribeStorage, () => readStorage(key), () => null);
}

/** "⌘" on Apple devices, "Ctrl" elsewhere. */
export function useModKey(): string {
  return useSyncExternalStore(noop, () => (/Mac|iPhone|iPad/.test(navigator.userAgent) ? "⌘" : "Ctrl"), () => "⌘");
}

export function useClientValue<T>(get: () => T, server: T): T {
  return useSyncExternalStore(noop, get, () => server);
}
