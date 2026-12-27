"use client";

import { createContext, useContext } from "react";
import { createStore } from "zustand";

export type BranchDraft = { text: string; busy: boolean; error: string | null };

// Virtuoso may unmount a scrolled-away editor during a request. Keep the draft
// with this session view until the request settles or the user cancels it.
export function createBranchEdits() {
  return createStore<ReadonlyMap<string, BranchDraft>>(() => new Map());
}

/**
 * What the conversation's messages can do besides showing themselves, provided by the session
 * page (a context, so memoized rows don't re-render when the page does).
 */
export interface TranscriptActions {
  edits?: ReturnType<typeof createBranchEdits>;
  /** Only devices that can choose a team may rate its specialists. */
  teamSessionId?: string;
  /** Starts a new branch of the conversation from just before message `uuid`, with `text` instead. */
  editMessage?(uuid: string, text: string): Promise<void>;
}

export const TranscriptActionsContext = createContext<TranscriptActions>({});

export const useTranscriptActions = () => useContext(TranscriptActionsContext);
