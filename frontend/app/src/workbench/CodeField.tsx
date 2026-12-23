import { createCodeField, type CodeField as Field, type FieldCompletion, type StyleSpans } from "@devforge/editor";
import { useEffect, useRef, type CSSProperties, type RefObject } from "react";

/** A small code editor for a text that is no file. Mount one per text: `key` it by what it edits. */
export interface CodeFieldProps {
  value: string;
  onValueChange: (text: string) => void;
  "aria-label": string;
  placeholder?: string;
  /** Characters that ask for completions as they are typed, besides words. */
  triggers?: string[];
  /** ⌘/Ctrl+Enter, with the text selected (empty when none is). */
  onSubmit?: (selected: string) => void;
  /** The colors of the text: flat `[from, to, …]` spans of each highlight style, in UTF-16. */
  highlight?: (text: string) => Promise<StyleSpans[]>;
  /** What can be written at an offset of the text. */
  complete?: (text: string, offset: number) => Promise<FieldCompletion[]>;
  /** Filled with the way to read the text selected. */
  field?: RefObject<{ selected(): string } | null>;
  style?: CSSProperties;
}

export function CodeField(props: CodeFieldProps) {
  const host = useRef<HTMLDivElement>(null);
  const editor = useRef<Field | null>(null);
  const now = useRef(props);
  now.current = props;

  useEffect(() => {
    if (!host.current) return;
    const first = now.current;
    const made = createCodeField(host.current, {
      text: first.value,
      label: first["aria-label"],
      ...(first.placeholder ? { placeholder: first.placeholder } : {}),
      ...(first.triggers ? { triggers: first.triggers } : {}),
      onChange: (text) => now.current.onValueChange(text),
      onSubmit: (selected) => now.current.onSubmit?.(selected),
      highlight: (text) => now.current.highlight?.(text) ?? Promise.resolve([]),
      complete: (text, offset) => now.current.complete?.(text, offset) ?? Promise.resolve([]),
    });
    editor.current = made;
    const { field } = first;
    if (field) field.current = made;
    return () => {
      if (field) field.current = null;
      editor.current = null;
      made.destroy();
    };
  }, []);

  useEffect(() => editor.current?.setText(props.value), [props.value]);

  return (
    <div
      ref={host}
      style={props.style}
      className="min-h-0 min-w-0 overflow-hidden rounded-control border border-border bg-surface focus-within:border-primary"
    />
  );
}
