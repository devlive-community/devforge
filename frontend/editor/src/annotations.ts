// Text a plugin puts beside each line, in a gutter left of the line numbers: who last changed
// the line and when, say. The annotations move with the lines as the text is edited; lines
// typed since have none.

import { RangeSet, StateEffect, StateField, type Extension } from "@codemirror/state";
import { EditorView, GutterMarker, gutter } from "@codemirror/view";

/** One line's annotation, as a plugin gives it. */
export interface AnnotationLine {
  /** From 1. */
  line: number;
  text: string;
  tooltip?: string | null;
  /** What to show after the text of the line while the cursor is on it. */
  inline?: string | null;
  /** Lines with the same key belong together. */
  key?: string | null;
}

class AnnotationMarker extends GutterMarker {
  readonly text: string;
  readonly tooltip: string | null;
  readonly shade: boolean;
  readonly first: boolean;

  constructor(text: string, tooltip: string | null, shade: boolean, first: boolean) {
    super();
    this.text = text;
    this.tooltip = tooltip;
    this.shade = shade;
    this.first = first;
  }

  override eq(other: GutterMarker): boolean {
    return (
      other instanceof AnnotationMarker &&
      other.text === this.text &&
      other.tooltip === this.tooltip &&
      other.shade === this.shade &&
      other.first === this.first
    );
  }

  override toDOM(): Node {
    const element = document.createElement("div");
    element.className = `cm-df-annotation${this.shade ? " cm-df-annotation-shade" : ""}`;
    // A run of lines of one key shows its text once, on its first line.
    element.textContent = this.first ? this.text : "";
    if (this.tooltip) element.title = this.tooltip;
    return element;
  }
}

/** Puts `lines` beside the text; `null` takes them away. */
export const setAnnotations = StateEffect.define<AnnotationLine[] | null>();

/** The markers for `lines` in a document of `count` lines at `lineStart(n)`. */
export function annotationMarkers(
  lines: AnnotationLine[],
  count: number,
  lineStart: (line: number) => number,
): RangeSet<GutterMarker> {
  const sorted = lines.filter((entry) => entry.line >= 1 && entry.line <= count).sort((a, b) => a.line - b.line);
  const ranges = [];
  let shade = false;
  let previous: AnnotationLine | null = null;
  for (const entry of sorted) {
    const key = entry.key ?? `${entry.line}`;
    const together = previous !== null && previous.line === entry.line - 1 && (previous.key ?? `${previous.line}`) === key;
    if (previous !== null && !together) shade = !shade;
    ranges.push(new AnnotationMarker(entry.text, entry.tooltip ?? null, shade, !together).range(lineStart(entry.line)));
    previous = entry;
  }
  return RangeSet.of(ranges);
}

const annotationField = StateField.define<RangeSet<GutterMarker> | null>({
  create: () => null,
  update(value, transaction) {
    let next = value ? value.map(transaction.changes) : null;
    for (const effect of transaction.effects) {
      if (effect.is(setAnnotations)) {
        const doc = transaction.state.doc;
        next = effect.value ? annotationMarkers(effect.value, doc.lines, (line) => doc.line(line).from) : null;
      }
    }
    return next;
  },
});

/** Whether `view` shows annotations now. */
export function hasAnnotations(view: EditorView): boolean {
  return view.state.field(annotationField, false) != null;
}

const annotationTheme = EditorView.theme({
  ".cm-df-annotations .cm-gutterElement": { padding: "0 8px 0 6px" },
  ".cm-df-annotation": {
    fontFamily: "var(--font-sans)",
    fontSize: "11px",
    color: "var(--df-fg-muted)",
    whiteSpace: "pre",
    maxWidth: "28ch",
    overflow: "hidden",
    textOverflow: "ellipsis",
  },
  ".cm-df-annotations .cm-gutterElement:has(.cm-df-annotation-shade)": { backgroundColor: "var(--df-hover)" },
});

/** The annotation gutter; empty, and taking no room, until annotations are set. */
export function annotations(): Extension {
  return [
    annotationField,
    gutter({
      class: "cm-df-annotations",
      markers: (view) => view.state.field(annotationField, false) ?? RangeSet.empty,
    }),
    annotationTheme,
  ];
}
