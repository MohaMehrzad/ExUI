"use client";

// Requests between the session panel and the transcript: "show this tool call in the
// conversation". The transcript scrolls to it, opens it and moves focus there.

import { create } from "zustand";

interface SessionUi {
  /** The tool call to bring into view, and a counter so asking twice works twice. */
  reveal: { toolId: string; nonce: number } | null;
  revealTool(toolId: string): void;
}

export const useSessionUi = create<SessionUi>((set, get) => ({
  reveal: null,
  revealTool: (toolId) => set({ reveal: { toolId, nonce: (get().reveal?.nonce ?? 0) + 1 } }),
}));
