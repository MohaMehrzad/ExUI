"use client";

import { useSyncExternalStore } from "react";

interface Entry<T> {
  value: T;
  original: T;
  hash: string;
  saving: boolean;
}

// The browser tab owns edits, including while a section or project is
// unmounted. Never store settings, credentials or file text in web storage.
const drafts = new Map<string, Entry<unknown>>();
const listeners = new Set<() => void>();
const warn = (event: BeforeUnloadEvent) => {
  event.preventDefault();
  event.returnValue = true;
};
function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

function write(key: string, next: Entry<unknown> | undefined) {
  if (next) drafts.set(key, next);
  else drafts.delete(key);
  if (drafts.size) window.addEventListener("beforeunload", warn);
  else window.removeEventListener("beforeunload", warn);
  listeners.forEach((listener) => listener());
}

const empty = () => undefined;

export function useControlDraft<T>(
  key: string, source: T, hash: string, same: (a: T, b: T) => boolean = Object.is,
) {
  const read = () => drafts.get(key) as Entry<T> | undefined;
  const entry = useSyncExternalStore(subscribe, read, empty);
  const set = (value: T | ((current: T) => T)) => {
    const prior = read();
    const current = prior ? prior.value : source;
    const next = typeof value === "function" ? (value as (current: T) => T)(current) : value;
    if (Object.is(current, next)) return;
    if (!prior?.saving && same(next, source)) write(key, undefined);
    else write(key, { hash: prior?.hash ?? hash, original: prior?.original ?? source, value: next, saving: !!prior?.saving });
  };

  const discard = () => { if (!read()?.saving) write(key, undefined); };

  // A new edit can even revert to the pre-save content. Keep it until
  // we know which version actually reached disk.
  const save = async (submit: (value: T, baseHash: string) => Promise<{ hash: string }>, replaceHash?: string) => {
    const prior = read();
    if (prior?.saving || prior !== entry) return;
    const value = prior?.value ?? source;
    const baseHash = replaceHash ?? prior?.hash ?? hash;
    write(key, { hash: prior?.hash ?? hash, original: prior?.original ?? source, value, saving: true });
    try {
      const saved = await submit(value, baseHash);
      const current = read();
      if (current?.saving) {
        write(key, same(current.value, value) ? undefined : { hash: saved.hash, value: current.value, original: value, saving: false });
      }
    } catch (error) {
      const current = read();
      if (current?.saving) write(key, { ...current, saving: false });
      throw error;
    }
  };

  return {
    value: entry?.value ?? source,
    original: entry?.original ?? source,
    dirty: !!entry,
    saving: !!entry?.saving,
    changed: !!entry && !entry.saving && hash !== entry.hash,
    set, save, discard,
    rebase: (value: T) => {
      if (read() !== entry || entry?.saving) return;
      write(key, same(value, source) ? undefined : { hash, original: source, value, saving: false });
    },
    // Ignore delayed version loads if the user has edited in the meantime.
    setIfCurrent: (value: T) => {
      if (read() !== entry || entry?.saving) return false;
      set(value);
      return true;
    },
  };
}
