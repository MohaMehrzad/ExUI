// Tiny toast store: transient confirmations ("Saved · Undo") and errors.

import { create } from "zustand";

export type ToastTone = "neutral" | "success" | "error";

export interface Toast {
  id: number;
  title: string;
  description?: string;
  tone: ToastTone;
  action?: { label: string; run(): void | Promise<void> };
  /** ms; 0 = until dismissed. */
  duration: number;
}

interface ToastState {
  toasts: Toast[];
  push(t: Omit<Toast, "id" | "tone" | "duration"> & Partial<Pick<Toast, "tone" | "duration">>): number;
  dismiss(id: number): void;
}

let nextId = 1;
const MAX_TOASTS = 3;
const DEFAULT_MS = 6000;

export const useToasts = create<ToastState>((set) => ({
  toasts: [],
  push(t) {
    const id = nextId++;
    const toast: Toast = { tone: "neutral", duration: t.action ? 8000 : DEFAULT_MS, ...t, id };
    set((s) => ({ toasts: [...s.toasts, toast].slice(-MAX_TOASTS) }));
    return id;
  },
  dismiss(id) {
    set((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) }));
  },
}));

export const toast = {
  success: (title: string, extra?: Partial<Omit<Toast, "id" | "title">>) => useToasts.getState().push({ title, tone: "success", ...extra }),
  error: (title: string, description?: string) => useToasts.getState().push({ title, description, tone: "error", duration: 10_000 }),
  info: (title: string, extra?: Partial<Omit<Toast, "id" | "title">>) => useToasts.getState().push({ title, ...extra }),
};

/** Message for an unknown thrown value. */
export function errorMessage(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}
