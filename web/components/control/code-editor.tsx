"use client";

import dynamic from "next/dynamic";
import type { CodeEditorProps } from "@/components/control/code-editor-impl";

export type { CodeEditorProps, CodeLanguage } from "@/components/control/code-editor-impl";

/** CodeMirror is only downloaded when an editor is actually shown. */
export const CodeEditor = dynamic<CodeEditorProps>(() => import("@/components/control/code-editor-impl"), {
  ssr: false,
  loading: () => <div aria-busy="true" aria-label="Loading editor" className="skeleton h-40 rounded-[10px]" />,
});
