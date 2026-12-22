// Bars beside the text telling which lines a run went through. They follow the text as it is
// edited; a line typed since has none.

import { RangeSet, StateEffect, StateField, type Extension } from "@codemirror/state";
import { EditorView, GutterMarker, gutter } from "@codemirror/view";

/** The lines that hold code, counted from 1. */
export interface CoverageLines {
  covered: number[];
  /** Those of which only a part ran, such as one branch. */
  partly: number[];
  missed: number[];
}

type Kind = keyof CoverageLines;

class CoverageMark extends GutterMarker {
  readonly kind: Kind;
  readonly title: string;

  constructor(kind: Kind, title: string) {
    super();
    this.kind = kind;
    this.title = title;
  }

  override eq(other: GutterMarker): boolean {
    return other instanceof CoverageMark && other.kind === this.kind && other.title === this.title;
  }

  override toDOM(): Node {
    const mark = document.createElement("div");
    mark.className = `cm-df-covered cm-df-covered-${this.kind}`;
    mark.title = this.title;
    return mark;
  }
}

/** Shows `lines`, each kind with its title; `null` takes the bars away. */
export const setCoverage = StateEffect.define<{ lines: CoverageLines; titles: Record<Kind, string> } | null>();

/** One bar per line of a document of `count` lines at `lineStart(n)` (n from 1). */
export function coverageSet(
  lines: CoverageLines,
  titles: Record<Kind, string>,
  count: number,
  lineStart: (line: number) => number,
): RangeSet<GutterMarker> {
  const kinds: Kind[] = ["covered", "partly", "missed"];
  return RangeSet.of(
    kinds.flatMap((kind) => {
      const mark = new CoverageMark(kind, titles[kind]);
      return lines[kind].filter((line) => line >= 1 && line <= count).map((line) => mark.range(lineStart(line)));
    }),
    true,
  );
}

const coverageField = StateField.define<RangeSet<GutterMarker>>({
  create: () => RangeSet.empty,
  update(value, transaction) {
    let next = value.map(transaction.changes);
    for (const effect of transaction.effects) {
      if (!effect.is(setCoverage)) continue;
      const doc = transaction.state.doc;
      next = effect.value ? coverageSet(effect.value.lines, effect.value.titles, doc.lines, (line) => doc.line(line).from) : RangeSet.empty;
    }
    return next;
  },
});

const coverageTheme = EditorView.theme({
  ".cm-df-coverage .cm-gutterElement": { padding: "0" },
  ".cm-df-covered": { height: "100%", width: "5px", opacity: "0.7" },
  ".cm-df-covered-covered": { backgroundColor: "var(--df-success)" },
  // Striped, to be told from what did not run by more than its color.
  ".cm-df-covered-partly": { backgroundImage: "repeating-linear-gradient(0deg, var(--df-warning) 0 3px, transparent 3px 5px)" },
  ".cm-df-covered-missed": { backgroundColor: "var(--df-danger)" },
});

/** The coverage gutter; it takes room only once lines have bars. */
export function coverage(): Extension {
  return [
    coverageField,
    gutter({ class: "cm-df-coverage", markers: (view) => view.state.field(coverageField) }),
    coverageTheme,
  ];
}
