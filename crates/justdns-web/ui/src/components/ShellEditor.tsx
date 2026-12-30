// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

import { useEffect, useRef } from "react";
import { EditorState, type Extension } from "@codemirror/state";
import { EditorView, keymap, lineNumbers, highlightActiveLine, highlightActiveLineGutter } from "@codemirror/view";
import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { StreamLanguage } from "@codemirror/language";
import { shell } from "@codemirror/legacy-modes/mode/shell";
import { autocompletion, type CompletionContext, type CompletionResult } from "@codemirror/autocomplete";
import { searchKeymap, highlightSelectionMatches } from "@codemirror/search";
import { HighlightStyle, syntaxHighlighting } from "@codemirror/language";
import { tags as t } from "@lezer/highlight";

const theme = EditorView.theme({
  "&": {
    fontSize: "0.82rem",
    fontFamily: "var(--font-mono)",
    background: "var(--field)",
    color: "var(--text)",
    borderRadius: "16px",
    border: "1px solid var(--line-strong)",
    minHeight: "200px",
    maxHeight: "400px",
  },
  "&.cm-focused": {
    outline: "2px solid transparent",
    borderColor: "var(--signal-strong)",
    boxShadow: "var(--focus-ring)",
  },
  ".cm-scroller": {
    overflow: "auto",
    fontFamily: "var(--font-mono)",
    lineHeight: "1.5",
  },
  ".cm-content": {
    padding: "12px 4px",
    caretColor: "var(--signal-strong)",
  },
  ".cm-gutters": {
    background: "var(--surface-sunken)",
    color: "var(--text-faint)",
    border: "none",
    borderRadius: "16px 0 0 16px",
  },
  ".cm-activeLineGutter": {
    background: "color-mix(in srgb, var(--signal) 12%, transparent)",
    color: "var(--text-muted)",
  },
  ".cm-activeLine": {
    background: "color-mix(in srgb, var(--signal) 6%, transparent)",
  },
  ".cm-selectionBackground": {
    background: "color-mix(in srgb, var(--signal) 20%, transparent) !important",
  },
  ".cm-cursor": {
    borderLeftColor: "var(--signal-strong)",
  },
  ".cm-tooltip": {
    background: "var(--glass-strong)",
    border: "1px solid var(--line-strong)",
    borderRadius: "12px",
    boxShadow: "var(--shadow)",
  },
  ".cm-tooltip-autocomplete ul li[aria-selected]": {
    background: "var(--signal-soft)",
    color: "var(--text)",
  },
});

const highlight = HighlightStyle.define([
  { tag: t.keyword, color: "var(--violet)" },
  { tag: t.string, color: "var(--signal-strong)" },
  { tag: t.comment, color: "var(--text-faint)", fontStyle: "italic" },
  { tag: t.variableName, color: "var(--rewrite)" },
  { tag: t.number, color: "var(--warn)" },
  { tag: t.operator, color: "var(--text-muted)" },
  { tag: t.meta, color: "var(--violet)" },
  { tag: t.atom, color: "var(--danger)" },
]);

const PLACEHOLDERS = [
  { label: "{{hostname}}", info: "Hostname des Ziels" },
  { label: "{{ip}}", info: "IP-Adresse des Ziels" },
  { label: "{{user}}", info: "SSH-Benutzername" },
  { label: "{{port}}", info: "SSH-Port" },
];

function placeholderComplete(context: CompletionContext): CompletionResult | null {
  const before = context.matchBefore(/\{\{?\w*/);
  if (!before) return null;
  if (before.from === before.to && !context.explicit) return null;
  return {
    from: before.from,
    options: PLACEHOLDERS.map((p) => ({
      label: p.label,
      info: p.info,
      type: "variable",
    })),
  };
}

interface ShellEditorProps {
  value: string;
  onChange: (value: string) => void;
}

export function ShellEditor({ value, onChange }: ShellEditorProps) {
  const containerRef = useRef<HTMLDivElement>(null);
  const viewRef = useRef<EditorView | null>(null);
  const onChangeRef = useRef(onChange);
  onChangeRef.current = onChange;

  useEffect(() => {
    if (!containerRef.current) return;

    const updateListener = EditorView.updateListener.of((update) => {
      if (update.docChanged) {
        onChangeRef.current(update.state.doc.toString());
      }
    });

    const extensions: Extension[] = [
      lineNumbers(),
      highlightActiveLine(),
      highlightActiveLineGutter(),
      history(),
      StreamLanguage.define(shell),
      syntaxHighlighting(highlight),
      autocompletion({ override: [placeholderComplete] }),
      highlightSelectionMatches(),
      keymap.of([...defaultKeymap, ...historyKeymap, ...searchKeymap]),
      theme,
      updateListener,
      EditorView.lineWrapping,
    ];

    const state = EditorState.create({
      doc: value,
      extensions,
    });

    const view = new EditorView({
      state,
      parent: containerRef.current,
    });

    viewRef.current = view;
    return () => {
      view.destroy();
      viewRef.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    const current = view.state.doc.toString();
    if (current !== value) {
      view.dispatch({
        changes: { from: 0, to: current.length, insert: value },
      });
    }
  }, [value]);

  return <div ref={containerRef} />;
}
