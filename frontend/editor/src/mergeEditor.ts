// A three-way merge editor: the two versions to merge (ours left, theirs right, read-only) and
// the result between them, editable. The result starts as the merge of what each side changed
// from their common base, with every conflict showing the base's lines; a conflict is resolved
// by taking one side, both, or by editing it. The panes scroll together, region by region.

import { EditorState, RangeSet, RangeSetBuilder, StateEffect, StateField, type Extension } from "@codemirror/state";
import {
  Decoration,
  EditorView,
  GutterMarker,
  WidgetType,
  gutter,
  highlightSpecialChars,
  lineNumbers,
  type DecorationSet,
} from "@codemirror/view";

import { theme } from "./editor.ts";
import { linesText, merge3, splitLines, type LineRange, type Region, type RegionKind } from "./merge3.ts";

/** The three versions of a merge. */
export interface MergeTexts {
  base: string;
  ours: string;
  theirs: string;
}

/** Which side a conflict takes. */
export type MergeChoice = "ours" | "theirs" | "both";

/** Words the editor shows, in the user's language. */
export interface MergeLabels {
  acceptOurs: string;
  acceptTheirs: string;
}

/** A merge editor in a page. */
export interface MergeEditor {
  /** The result as it is now. */
  result(): string;
  /** How many conflicts there are, and how many are not resolved yet. */
  conflicts(): { total: number; unresolved: number };
  /** The conflict the user is at (its number among the conflicts), or -1. */
  current(): number;
  /** Goes to the next (`1`) or previous (`-1`) conflict not resolved yet; false when none. */
  go(direction: 1 | -1): boolean;
  /** Resolves conflict `index` (the current one when left out) by taking a side. */
  accept(choice: MergeChoice, index?: number): void;
  /** Resolves every conflict not resolved yet by taking `choice`. */
  acceptAll(choice: "ours" | "theirs"): void;
  /** Hears when the result or its conflicts change. */
  onChange(listener: () => void): void;
  destroy(): void;
}

/** A region of the result: where it is now, and how it merged. */
interface Placed {
  from: number;
  to: number;
  kind: RegionKind;
  /** Its number among the conflicts, -1 for others. */
  conflict: number;
  resolved: boolean;
}

const setResolved = StateEffect.define<{ conflict: number }>();

const placedField = StateField.define<Placed[]>({
  create: () => [],
  update(regions, tr) {
    let next = regions;
    if (tr.docChanged) {
      next = regions.map((region) => {
        const from = tr.changes.mapPos(region.from, -1);
        const to = Math.max(from, tr.changes.mapPos(region.to, 1));
        // An edit inside a conflict decides it.
        let touched = false;
        tr.changes.iterChangedRanges((fromA, toA) => {
          if (fromA <= region.to && toA >= region.from) touched = true;
        });
        const typed = tr.isUserEvent("input") || tr.isUserEvent("delete") || tr.isUserEvent("move");
        const resolved = region.resolved || (region.kind === "conflict" && touched && typed);
        return { ...region, from, to, resolved };
      });
    }
    for (const effect of tr.effects) {
      if (effect.is(setResolved)) {
        next = next.map((region) => (region.conflict === effect.value.conflict ? { ...region, resolved: true } : region));
      }
    }
    return next;
  },
});

class GapWidget extends WidgetType {
  constructor(readonly className: string) {
    super();
  }
  override eq(other: GapWidget): boolean {
    return other.className === this.className;
  }
  toDOM(): HTMLElement {
    const gap = document.createElement("div");
    gap.className = `cm-df-mergeGap ${this.className}`;
    return gap;
  }
}

function regionClass(kind: RegionKind, resolved: boolean): string {
  if (kind === "conflict") return resolved ? "cm-df-merge-resolved" : "cm-df-merge-conflict";
  return "cm-df-merge-changed";
}

/** Marks lines `[from, to)` (offsets of whole lines) of `state`, or a gap at `from` when empty. */
function mark(builder: { from: number; deco: Decoration }[], state: EditorState, from: number, to: number, className: string) {
  if (from >= to) {
    builder.push({ from, deco: Decoration.widget({ widget: new GapWidget(className), block: true, side: -1 }) });
    return;
  }
  const first = state.doc.lineAt(from).number;
  const last = state.doc.lineAt(Math.max(from, to - 1)).number;
  for (let n = first; n <= last; n++) {
    builder.push({ from: state.doc.line(n).from, deco: Decoration.line({ class: className }) });
  }
}

function sorted(marks: { from: number; deco: Decoration }[]): DecorationSet {
  const builder = new RangeSetBuilder<Decoration>();
  marks.sort((a, b) => a.from - b.from || (a.deco.spec.block ? -1 : 1) - (b.deco.spec.block ? -1 : 1));
  for (const { from, deco } of marks) builder.add(from, from, deco);
  return builder.finish();
}

const resultDecorations = EditorView.decorations.compute([placedField], (state) => {
  const marks: { from: number; deco: Decoration }[] = [];
  for (const region of state.field(placedField)) {
    if (region.kind === "same") continue;
    mark(marks, state, region.from, region.to, regionClass(region.kind, region.resolved));
  }
  return sorted(marks);
});

/** The offset where line `line` (from 0) of `state` starts; its end when past the last line. */
function lineStart(state: EditorState, line: number): number {
  return line >= state.doc.lines ? state.doc.length : state.doc.line(line + 1).from;
}

/**
 * The line (from 0) starting at `offset`, counting as [`splitLines`] does: the end of a text
 * not ending in a line break is past its last line.
 */
function lineIndex(state: EditorState, offset: number): number {
  const line = state.doc.lineAt(offset);
  return offset === line.from || offset < state.doc.length ? line.number - 1 : line.number;
}

/** Offsets of lines `range` in `state`, whole lines with their breaks. */
function offsets(state: EditorState, range: LineRange): { from: number; to: number } {
  return { from: lineStart(state, range.from), to: lineStart(state, range.to) };
}

const mergeTheme = EditorView.theme({
  ".cm-df-merge-changed": { backgroundColor: "var(--df-info-soft)" },
  ".cm-df-merge-conflict": { backgroundColor: "var(--df-danger-soft)" },
  ".cm-df-merge-resolved": { backgroundColor: "var(--df-success-soft)" },
  ".cm-df-mergeGap": { height: "2px" },
  ".cm-df-mergeGap.cm-df-merge-changed": { backgroundColor: "var(--df-info)" },
  ".cm-df-mergeGap.cm-df-merge-conflict": { backgroundColor: "var(--df-danger)" },
  ".cm-df-mergeGap.cm-df-merge-resolved": { backgroundColor: "var(--df-success)" },
  ".cm-df-mergeActions": { width: "20px" },
  ".cm-df-mergeAccept": {
    border: "0",
    padding: "0",
    width: "18px",
    background: "transparent",
    color: "var(--df-primary)",
    font: "inherit",
    fontWeight: "600",
    cursor: "default",
  },
  ".cm-df-mergeAccept:hover": { color: "var(--df-primary-hover, var(--df-primary))", backgroundColor: "var(--df-hover)" },
});

class AcceptMarker extends GutterMarker {
  constructor(
    readonly label: string,
    readonly glyph: string,
    readonly onAccept: () => void,
  ) {
    super();
  }
  override eq(other: AcceptMarker): boolean {
    return other.label === this.label && other.glyph === this.glyph && other.onAccept === this.onAccept;
  }
  override toDOM(): Node {
    const button = document.createElement("button");
    button.type = "button";
    button.className = "cm-df-mergeAccept";
    button.textContent = this.glyph;
    button.title = this.label;
    button.setAttribute("aria-label", this.label);
    button.addEventListener("mousedown", (event) => event.preventDefault());
    button.addEventListener("click", (event) => {
      event.preventDefault();
      this.onAccept();
    });
    return button;
  }
}

const setSideMarkers = StateEffect.define<RangeSet<GutterMarker>>();
const sideMarkers = StateField.define<RangeSet<GutterMarker>>({
  create: () => RangeSet.empty,
  update(markers, tr) {
    for (const effect of tr.effects) if (effect.is(setSideMarkers)) return effect.value;
    return markers;
  },
});

function sideExtensions(decorations: DecorationSet): Extension[] {
  return [
    EditorState.readOnly.of(true),
    EditorView.editable.of(false),
    sideMarkers,
    gutter({ class: "cm-df-mergeActions", markers: (view) => view.state.field(sideMarkers) }),
    lineNumbers(),
    highlightSpecialChars(),
    EditorView.decorations.of(decorations),
    theme,
    mergeTheme,
  ];
}

/** Shows a merge of `texts` in `parent`, in three panes. */
export function createMergeEditor(parent: HTMLElement, texts: MergeTexts, labels: MergeLabels): MergeEditor {
  const base = splitLines(texts.base);
  const ours = splitLines(texts.ours);
  const theirs = splitLines(texts.theirs);
  const regions: Region[] = merge3(base, ours, theirs);
  const conflicts = regions.filter((region) => region.kind === "conflict");

  // The starting result, and where each region is in it.
  let text = "";
  const placed: Placed[] = [];
  let conflictNumber = 0;
  for (const region of regions) {
    const part =
      region.kind === "theirs" ? linesText(theirs, region.theirs) : region.kind === "conflict" ? linesText(base, region.base) : linesText(ours, region.ours);
    placed.push({
      from: text.length,
      to: text.length + part.length,
      kind: region.kind,
      conflict: region.kind === "conflict" ? conflictNumber++ : -1,
      resolved: false,
    });
    text += part;
  }

  const listeners: (() => void)[] = [];
  const changed = () => listeners.forEach((listener) => listener());
  let currentConflict = conflicts.length > 0 ? 0 : -1;

  const sideDecorations = (lines: string[], key: "ours" | "theirs") => {
    const doc = EditorState.create({ doc: lines.join("") });
    const marks: { from: number; deco: Decoration }[] = [];
    for (const region of regions) {
      const showChange = region.kind === "conflict" || region.kind === "both" || region.kind === key;
      if (!showChange) continue;
      const { from, to } = offsets(doc, region[key]);
      mark(marks, doc, from, to, regionClass(region.kind === "conflict" ? "conflict" : "ours", false));
    }
    return sorted(marks);
  };

  const container = document.createElement("div");
  container.className = "cm-df-mergeEditor";
  container.style.cssText = "display:grid;grid-template-columns:1fr 1fr 1fr;height:100%;min-height:0";
  parent.appendChild(container);
  const pane = (border: boolean) => {
    const div = document.createElement("div");
    div.style.cssText = `min-width:0;min-height:0;height:100%;overflow:hidden${border ? ";border-left:1px solid var(--df-border)" : ""}`;
    container.appendChild(div);
    return div;
  };

  const left = new EditorView({
    parent: pane(false),
    state: EditorState.create({ doc: texts.ours, extensions: sideExtensions(sideDecorations(ours, "ours")) }),
  });
  const middle = new EditorView({
    parent: pane(true),
    state: EditorState.create({
      doc: text,
      extensions: [
        placedField.init(() => placed),
        lineNumbers(),
        highlightSpecialChars(),
        resultDecorations,
        theme,
        mergeTheme,
        EditorView.updateListener.of((update) => {
          if (update.docChanged || update.transactions.some((tr) => tr.effects.some((e) => e.is(setResolved)))) {
            refreshMarkers();
            changed();
          }
          if (update.selectionSet) {
            const head = update.state.selection.main.head;
            const at = update.state.field(placedField).find((r) => r.conflict >= 0 && head >= r.from && head <= r.to);
            if (at && at.conflict !== currentConflict) {
              currentConflict = at.conflict;
              changed();
            }
          }
        }),
      ],
    }),
  });
  const right = new EditorView({
    parent: pane(true),
    state: EditorState.create({ doc: texts.theirs, extensions: sideExtensions(sideDecorations(theirs, "theirs")) }),
  });

  const accept = (choice: MergeChoice, index = currentConflict) => {
    const region = conflicts[index];
    if (!region) return;
    const where = middle.state.field(placedField).find((r) => r.conflict === index);
    if (!where) return;
    const insert =
      choice === "ours"
        ? linesText(ours, region.ours)
        : choice === "theirs"
          ? linesText(theirs, region.theirs)
          : withBreak(linesText(ours, region.ours)) + linesText(theirs, region.theirs);
    middle.dispatch({
      changes: { from: where.from, to: where.to, insert },
      effects: setResolved.of({ conflict: index }),
      userEvent: "merge.accept",
    });
  };

  function refreshMarkers() {
    const resolved = new Set(middle.state.field(placedField).filter((r) => r.resolved).map((r) => r.conflict));
    const build = (view: EditorView, key: "ours" | "theirs", glyph: string, label: string) => {
      const builder = new RangeSetBuilder<GutterMarker>();
      conflicts.forEach((region, index) => {
        if (resolved.has(index)) return;
        const line = Math.min(region[key].from, Math.max(0, view.state.doc.lines - 1));
        builder.add(lineStart(view.state, line), lineStart(view.state, line), new AcceptMarker(label, glyph, () => accept(key, index)));
      });
      view.dispatch({ effects: setSideMarkers.of(builder.finish()) });
    };
    build(left, "ours", "»", labels.acceptOurs);
    build(right, "theirs", "«", labels.acceptTheirs);
  }
  refreshMarkers();

  // Scrolling one pane scrolls the others to the same place of the same region.
  const panes = [left, middle, right] as const;
  const lineRanges = (which: number): LineRange[] => {
    if (which === 0) return regions.map((r) => r.ours);
    if (which === 2) return regions.map((r) => r.theirs);
    const state = middle.state;
    return state.field(placedField).map((r) => ({ from: lineIndex(state, r.from), to: lineIndex(state, r.to) }));
  };
  let syncing = false;
  const sync = (source: number) => {
    if (syncing) return;
    syncing = true;
    const view = panes[source]!;
    const top = view.lineBlockAtHeight(view.scrollDOM.scrollTop);
    const line = view.state.doc.lineAt(top.from).number - 1;
    const within = (view.scrollDOM.scrollTop - top.top) / Math.max(1, top.height);
    const own = lineRanges(source);
    const index = Math.max(0, own.findIndex((r) => line >= r.from && line < Math.max(r.to, r.from + 1)));
    const offset = own[index] ? line - own[index].from : 0;
    panes.forEach((other, which) => {
      if (which === source) return;
      const range = lineRanges(which)[index];
      if (!range) return;
      const target = Math.min(range.from + Math.max(0, Math.min(offset, range.to - range.from - 1)), other.state.doc.lines - 1);
      const block = other.lineBlockAt(lineStart(other.state, Math.max(0, target)));
      other.scrollDOM.scrollTop = block.top + within * block.height;
    });
    requestAnimationFrame(() => {
      syncing = false;
    });
  };
  const scrollers = panes.map((view, which) => {
    const listener = () => sync(which);
    view.scrollDOM.addEventListener("scroll", listener);
    return () => view.scrollDOM.removeEventListener("scroll", listener);
  });

  const reveal = (index: number) => {
    const where = middle.state.field(placedField).find((r) => r.conflict === index);
    const region = conflicts[index];
    if (!where || !region) return;
    middle.dispatch({
      selection: { anchor: where.from },
      effects: EditorView.scrollIntoView(where.from, { y: "center" }),
    });
    for (const [view, key] of [[left, "ours"], [right, "theirs"]] as const) {
      const at = lineStart(view.state, Math.min(region[key].from, view.state.doc.lines - 1));
      view.dispatch({ effects: EditorView.scrollIntoView(at, { y: "center" }) });
    }
  };

  if (currentConflict >= 0) requestAnimationFrame(() => reveal(currentConflict));

  return {
    result: () => middle.state.doc.toString(),
    conflicts: () => ({
      total: conflicts.length,
      unresolved: middle.state.field(placedField).filter((r) => r.conflict >= 0 && !r.resolved).length,
    }),
    current: () => currentConflict,
    go(direction) {
      const open = middle.state
        .field(placedField)
        .filter((r) => r.conflict >= 0 && !r.resolved)
        .map((r) => r.conflict);
      if (open.length === 0) return false;
      const next =
        direction > 0 ? (open.find((n) => n > currentConflict) ?? open[0]!) : ([...open].reverse().find((n) => n < currentConflict) ?? open[open.length - 1]!);
      currentConflict = next;
      reveal(next);
      changed();
      return true;
    },
    accept,
    acceptAll(choice) {
      const open = middle.state
        .field(placedField)
        .filter((r) => r.conflict >= 0 && !r.resolved)
        .map((r) => r.conflict);
      // From the end, so earlier offsets stay right; each accept maps the rest anyway.
      for (const index of open.reverse()) accept(choice, index);
    },
    onChange(listener) {
      listeners.push(listener);
    },
    destroy() {
      scrollers.forEach((stop) => stop());
      left.destroy();
      middle.destroy();
      right.destroy();
      container.remove();
    },
  };
}

/** `text` ending in a line break, so another text after it starts a line. */
function withBreak(text: string): string {
  return text === "" || text.endsWith("\n") ? text : `${text}\n`;
}
