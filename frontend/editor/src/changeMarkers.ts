// Bars beside the line numbers marking the lines changed since the file's base (its version
// in version control, say): added, changed, or a mark where lines were taken away. They follow
// the text as it is edited; clicking one asks the page to show the change.

import { RangeSet, StateEffect, StateField, type EditorState, type Extension } from "@codemirror/state";
import { EditorView, GutterMarker, gutter } from "@codemirror/view";

import { changesIn, lineChanges, rollback, type LineChange } from "./lineChanges.ts";

/** What a change is shown with. */
export interface ChangeHandlers {
  /** The user clicked the mark of `change`, `anchor` being the mark. */
  open(change: LineChange, anchor: HTMLElement): void;
}

interface Tracked {
  base: string;
  handlers: ChangeHandlers;
  changes: LineChange[];
}

/** Compares the text with `base` from now on, opening changes with `handlers`; `null` stops. */
export const setChangeBase = StateEffect.define<{ base: string; handlers: ChangeHandlers } | null>();

const trackedField = StateField.define<Tracked | null>({
  create: () => null,
  update(value, transaction) {
    let next = value;
    for (const effect of transaction.effects) {
      if (effect.is(setChangeBase)) {
        next = effect.value ? { ...effect.value, changes: lineChanges(effect.value.base, transaction.state.doc.toString()) } : null;
      }
    }
    if (next && next === value && transaction.docChanged) {
      next = { ...next, changes: lineChanges(next.base, transaction.state.doc.toString()) };
    }
    return next;
  },
});

class ChangeMark extends GutterMarker {
  readonly kind: string;

  constructor(kind: string) {
    super();
    this.kind = kind;
  }

  override eq(other: GutterMarker): boolean {
    return other instanceof ChangeMark && other.kind === this.kind;
  }

  override toDOM(): Node {
    const mark = document.createElement("div");
    mark.className = `cm-df-change cm-df-change-${this.kind}`;
    return mark;
  }
}

const MARKS = {
  added: new ChangeMark("added"),
  modified: new ChangeMark("modified"),
  deleted: new ChangeMark("deleted"),
  deletedBelow: new ChangeMark("deleted-below"),
};

/** The editor line (from 1) a change's mark sits on. */
function markLine(state: EditorState, change: LineChange): number {
  return Math.min(change.from + 1, state.doc.lines);
}

function marksOf(state: EditorState): RangeSet<GutterMarker> {
  const tracked = state.field(trackedField, false);
  if (!tracked) return RangeSet.empty;
  const ranges = [];
  for (const change of tracked.changes) {
    if (change.kind === "deleted") {
      const below = change.from + 1 > state.doc.lines;
      ranges.push((below ? MARKS.deletedBelow : MARKS.deleted).range(state.doc.line(markLine(state, change)).from));
      continue;
    }
    const mark = MARKS[change.kind];
    for (let line = change.from + 1; line <= Math.min(change.to, state.doc.lines); line++) {
      ranges.push(mark.range(state.doc.line(line).from));
    }
  }
  return RangeSet.of(ranges, true);
}

const marksField = StateField.define<RangeSet<GutterMarker>>({
  create: (state) => marksOf(state),
  update: (value, transaction) =>
    transaction.docChanged || transaction.effects.some((effect) => effect.is(setChangeBase)) ? marksOf(transaction.state) : value,
});

/** The change whose mark is on editor line `line` (from 1). */
function changeOnLine(state: EditorState, line: number): LineChange | undefined {
  const tracked = state.field(trackedField, false);
  return tracked?.changes.find((change) =>
    change.kind === "deleted" ? markLine(state, change) === line : line > change.from && line <= change.to,
  );
}

const changeTheme = EditorView.theme({
  ".cm-df-changes .cm-gutterElement": { padding: "0", width: "6px", cursor: "pointer" },
  ".cm-df-change": { height: "100%", width: "3px", marginLeft: "1px" },
  ".cm-df-change-added": { backgroundColor: "var(--df-success)" },
  ".cm-df-change-modified": { backgroundColor: "var(--df-info)" },
  ".cm-df-change-deleted, .cm-df-change-deleted-below": {
    width: "0",
    height: "0",
    marginLeft: "0",
    borderLeft: "5px solid var(--df-fg-subtle)",
    borderTop: "4px solid transparent",
    borderBottom: "4px solid transparent",
    transform: "translateY(-4px)",
  },
  ".cm-df-change-deleted-below": { transform: "translateY(calc(100% - 4px))" },
});

/** The changes gutter, between the other gutters and the text. */
export function changeMarkers(): Extension {
  return [
    trackedField,
    marksField,
    gutter({
      class: "cm-df-changes",
      markers: (view) => view.state.field(marksField),
      domEventHandlers: {
        mousedown(view, block, event) {
          const line = view.state.doc.lineAt(block.from).number;
          const change = changeOnLine(view.state, line);
          const tracked = view.state.field(trackedField, false);
          if (!change || !tracked) return false;
          const target = event.target instanceof HTMLElement ? event.target : view.dom;
          event.preventDefault();
          tracked.handlers.open(change, target.closest(".cm-gutterElement") ?? target);
          return true;
        },
      },
    }),
    changeTheme,
  ];
}

/** The changes since the base, or `null` when the text has no base. */
export function trackedChanges(state: EditorState): LineChange[] | null {
  return state.field(trackedField, false)?.changes ?? null;
}

/** The base the text is compared with, or `null`. */
export function trackedBase(state: EditorState): string | null {
  return state.field(trackedField, false)?.base ?? null;
}

/** Puts `changes` back as the base had them, as one undoable edit; false when there are none. */
export function rollbackChanges(view: EditorView, changes: readonly LineChange[]): boolean {
  const base = trackedBase(view.state);
  if (base === null || changes.length === 0) return false;
  const text = view.state.doc.toString();
  view.dispatch({ changes: changes.map((change) => rollback(base, text, change)), userEvent: "input.rollback" });
  return true;
}

/** Puts back the changes on the selected lines, or on the cursor's line. */
export function rollbackSelected(view: EditorView): boolean {
  const changes = trackedChanges(view.state);
  if (!changes) return false;
  const { doc, selection } = view.state;
  const found = new Set<LineChange>();
  for (const range of selection.ranges) {
    for (const change of changesIn(changes, doc.lineAt(range.from).number - 1, doc.lineAt(range.to).number - 1)) found.add(change);
  }
  return rollbackChanges(view, [...found]);
}

/** Moves the cursor to the next change after it (`forward`) or the one before, round the end. */
export function gotoChange(view: EditorView, forward: boolean): boolean {
  return gotoAmong(view, trackedChanges(view.state) ?? [], forward);
}

/** `gotoChange` among `changes`. */
export function gotoAmong(view: EditorView, changes: readonly LineChange[], forward: boolean): boolean {
  if (changes.length === 0) return false;
  const { doc } = view.state;
  const here = doc.lineAt(view.state.selection.main.head).number - 1;
  const start = (change: LineChange) => Math.min(change.from, doc.lines - 1);
  const ordered = forward ? changes : [...changes].reverse();
  const next =
    ordered.find((change) => (forward ? start(change) > here : change.to <= here && start(change) < here)) ?? ordered[0]!;
  const pos = doc.line(start(next) + 1).from;
  view.dispatch({ selection: { anchor: pos }, effects: EditorView.scrollIntoView(pos, { y: "center" }) });
  return true;
}
