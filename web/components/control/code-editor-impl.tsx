"use client";

// CodeMirror 6 editor (loaded lazily by code-editor.tsx). Colours come from the app's CSS
// variables, so one theme works in light and dark mode.

import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { json, jsonParseLinter } from "@codemirror/lang-json";
import { markdown } from "@codemirror/lang-markdown";
import { yaml } from "@codemirror/lang-yaml";
import { bracketMatching, HighlightStyle, indentOnInput, syntaxHighlighting } from "@codemirror/language";
import { linter, lintGutter } from "@codemirror/lint";
import { Compartment, EditorState, Transaction, type Extension } from "@codemirror/state";
import { drawSelection, EditorView, highlightActiveLine, keymap, lineNumbers, placeholder as cmPlaceholder } from "@codemirror/view";
import { tags as t } from "@lezer/highlight";
import { useEffect, useRef } from "react";

export type CodeLanguage = "text" | "json" | "yaml" | "markdown";

export interface CodeEditorProps {
  value: string;
  onChange?(value: string): void;
  language: CodeLanguage;
  readOnly?: boolean;
  ariaLabel: string;
  placeholder?: string;
  minHeight?: number;
  maxHeight?: number;
  /** ⌘S / Ctrl+S */
  onSave?(): void;
}

const highlight = HighlightStyle.define([
  { tag: [t.propertyName, t.attributeName], color: "var(--accent)" },
  { tag: [t.string, t.special(t.string)], color: "var(--ok)" },
  { tag: [t.number, t.bool, t.null, t.atom], color: "var(--warn)" },
  { tag: [t.keyword, t.definitionKeyword], color: "var(--accent)" },
  { tag: t.comment, color: "var(--fg-faint)", fontStyle: "italic" },
  { tag: [t.heading, t.heading1, t.heading2, t.heading3], fontWeight: "600", color: "var(--fg)" },
  { tag: t.emphasis, fontStyle: "italic" },
  { tag: t.strong, fontWeight: "600" },
  { tag: [t.link, t.url], color: "var(--accent)", textDecoration: "underline" },
  { tag: [t.monospace], color: "var(--fg-muted)" },
  { tag: [t.meta, t.processingInstruction], color: "var(--fg-faint)" },
  { tag: t.invalid, color: "var(--danger)" },
]);

const theme = EditorView.theme({
  "&": { backgroundColor: "var(--code-bg)", color: "var(--fg)", fontSize: "12.5px", borderRadius: "10px" },
  "&.cm-focused": { outline: "2px solid var(--accent-soft)", outlineOffset: "0" },
  ".cm-scroller": { fontFamily: "var(--font-mono, ui-monospace, SFMono-Regular, Menlo, monospace)", lineHeight: "1.6" },
  ".cm-content": { padding: "10px 0", caretColor: "var(--fg)" },
  ".cm-line": { padding: "0 12px" },
  ".cm-gutters": { backgroundColor: "transparent", color: "var(--fg-faint)", border: "none" },
  ".cm-activeLine, .cm-activeLineGutter": { backgroundColor: "var(--subtle)" },
  "&.cm-focused .cm-selectionBackground, .cm-selectionBackground, ::selection": { backgroundColor: "var(--accent-soft) !important" },
  ".cm-cursor": { borderLeftColor: "var(--fg)" },
  ".cm-placeholder": { color: "var(--fg-faint)" },
  ".cm-tooltip": { backgroundColor: "var(--surface)", border: "1px solid var(--line)", borderRadius: "8px", color: "var(--fg)" },
  ".cm-diagnostic-error": { borderLeftColor: "var(--danger)" },
  ".cm-lintRange-error": { backgroundImage: "none", textDecoration: "underline wavy var(--danger)" },
});

function languageExtensions(lang: CodeLanguage): Extension[] {
  switch (lang) {
    case "json":
      return [json(), linter(jsonParseLinter(), { delay: 300 }), lintGutter(), lineNumbers()];
    case "text":
      return [lineNumbers(), EditorView.lineWrapping];
    case "yaml":
      return [yaml(), lineNumbers()];
    case "markdown":
      return [markdown(), EditorView.lineWrapping];
  }
}

export default function CodeEditorImpl({ value, onChange, language, readOnly, ariaLabel, placeholder, minHeight = 160, maxHeight = 560, onSave }: CodeEditorProps) {
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  const callbacks = useRef({ onChange, onSave });
  const readOnlyCompartment = useRef(new Compartment());

  useEffect(() => {
    callbacks.current = { onChange, onSave };
  });

  // Create once per language; later value changes are applied as transactions below.
  useEffect(() => {
    if (!host.current) return;
    const state = EditorState.create({
      doc: value,
      extensions: [
        history(),
        drawSelection(),
        indentOnInput(),
        bracketMatching(),
        highlightActiveLine(),
        syntaxHighlighting(highlight),
        keymap.of([
          { key: "Mod-s", preventDefault: true, run: () => (callbacks.current.onSave?.(), true) },
          ...defaultKeymap,
          ...historyKeymap,
          indentWithTab,
        ]),
        theme,
        EditorView.theme({ "&": { minHeight: `${minHeight}px`, maxHeight: `${maxHeight}px` }, ".cm-scroller": { overflow: "auto" } }),
        EditorView.contentAttributes.of({ "aria-label": ariaLabel }),
        readOnlyCompartment.current.of([EditorState.readOnly.of(!!readOnly), EditorView.editable.of(!readOnly)]),
        placeholder ? cmPlaceholder(placeholder) : [],
        EditorView.updateListener.of((u) => {
          if (u.transactions.some((tr) => tr.docChanged && !tr.annotation(Transaction.remote))) callbacks.current.onChange?.(u.state.doc.toString());
        }),
        ...languageExtensions(language),
      ],
    });
    const v = new EditorView({ state, parent: host.current });
    view.current = v;
    return () => {
      v.destroy();
      view.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- value/readOnly are synced by the effects below
  }, [language, ariaLabel, placeholder, minHeight, maxHeight]);

  // External value changes (reload, undo from elsewhere) replace the document.
  useEffect(() => {
    const v = view.current;
    if (v && v.state.doc.toString() !== value) {
      v.dispatch({
        changes: { from: 0, to: v.state.doc.length, insert: value },
        annotations: [Transaction.remote.of(true), Transaction.addToHistory.of(false)],
      });
    }
  }, [value]);

  useEffect(() => {
    view.current?.dispatch({
      effects: readOnlyCompartment.current.reconfigure([EditorState.readOnly.of(!!readOnly), EditorView.editable.of(!readOnly)]),
    });
  }, [readOnly]);

  return <div ref={host} className="overflow-hidden rounded-[10px] border border-line" />;
}
