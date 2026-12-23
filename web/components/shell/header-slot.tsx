"use client";

// Lets a page render its own controls into the shell's top bar.

import { useEffect, type ReactNode } from "react";
import { create } from "zustand";

const useHeader = create<{ node: ReactNode; set(n: ReactNode): void }>((set) => ({ node: null, set: (node) => set({ node }) }));

export function HeaderSlot() {
  const node = useHeader((s) => s.node);
  return <>{node}</>;
}

export function usePageHeader(node: ReactNode) {
  const set = useHeader((s) => s.set);
  useEffect(() => {
    set(node);
  });
  useEffect(() => () => set(null), [set]);
}
