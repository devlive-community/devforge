// Merge conflicts left in the text: what lies between `<<<<<<<` and `>>>>>>>`. Each side is
// colored, and buttons above the conflict put one of them, or both, in its place.

import { type EditorState, type Extension, Facet, type Range, StateField, type Text } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, WidgetType } from "@codemirror/view";

/** Which side of a conflict is kept; `both` has ours first. */
export type ConflictSide = "ours" | "theirs" | "both";

/** The words of the buttons. */
export type ConflictTexts = Record<ConflictSide, string> & { conflict: string };

/** A conflict, by the first positions of its marker lines and of what follows it. */
export interface Conflict {
  from: number;
  /** Where the common ancestor begins, when the text has it (`|||||||`). */
  base: number | null;
  middle: number;
  end: number;
  to: number;
}

const marks = (line: string, sign: string) => line.startsWith(sign.repeat(7)) && (line.length === 7 || line[7] === " ");
/** Whether a line may be one of a conflict's. */
const isMarker = (line: string) => /^(<{7}|\|{7}|={7}|>{7})( |$)/.test(line);

/** The complete conflicts of `doc`, in order. */
export function findConflicts(doc: Text): Conflict[] {
  const found: Conflict[] = [];
  let from = -1;
  let base: number | null = null;
  let middle = -1;
  let at = 0;
  for (const lines = doc.iterLines(); !lines.next().done; at += lines.value.length + 1) {
    const line = lines.value;
    // Most lines are told by their first character.
    if (!isMarker(line)) continue;
    if (marks(line, "<")) [from, base, middle] = [at, null, -1];
    else if (from < 0) continue;
    else if (marks(line, "|") && middle < 0) base ??= at;
    else if (line === "=======" && middle < 0) middle = at;
    else if (marks(line, ">") && middle >= 0) {
      found.push({ from, base, middle, end: at, to: Math.min(doc.length, at + line.length + 1) });
      from = -1;
    }
  }
  return found;
}

/** What `side` of `conflict` leaves in its place. */
export function sideOf(doc: Text, conflict: Conflict, side: ConflictSide): string {
  const after = (at: number) => Math.min(doc.length, doc.lineAt(at).to + 1);
  const ours = doc.sliceString(after(conflict.from), conflict.base ?? conflict.middle);
  const theirs = doc.sliceString(after(conflict.middle), conflict.end);
  const text = side === "ours" ? ours : side === "theirs" ? theirs : ours + theirs;
  // A file that ends with the marker has no line break after it, and gets none.
  const closed = conflict.to > doc.lineAt(conflict.end).to;
  return closed ? text : text.replace(/\n$/, "");
}

class Buttons extends WidgetType {
  readonly texts: ConflictTexts;

  constructor(texts: ConflictTexts) {
    super();
    this.texts = texts;
  }

  override eq(other: WidgetType): boolean {
    return other instanceof Buttons && other.texts === this.texts;
  }

  override toDOM(view: EditorView): HTMLElement {
    const bar = document.createElement("div");
    bar.className = "cm-df-conflict-bar";
    bar.setAttribute("role", "group");
    bar.setAttribute("aria-label", this.texts.conflict);
    for (const side of ["ours", "theirs", "both"] as const) {
      const button = document.createElement("button");
      button.type = "button";
      button.textContent = this.texts[side];
      button.addEventListener("mousedown", (event) => event.preventDefault());
      button.addEventListener("click", () => {
        // Where the conflict is now: the text above it may have changed since this was drawn.
        const at = view.posAtDOM(bar);
        const conflict = view.state.field(conflictField).conflicts.find((c) => c.from === at);
        if (!conflict) return;
        view.dispatch({
          changes: { from: conflict.from, to: conflict.to, insert: sideOf(view.state.doc, conflict, side) },
          selection: { anchor: conflict.from },
          userEvent: "input.resolve",
        });
        view.focus();
      });
      bar.append(button);
    }
    return bar;
  }

  override ignoreEvent(): boolean {
    return true;
  }
}

interface Shown {
  conflicts: Conflict[];
  decorations: DecorationSet;
}

const lineOf = (kind: string) => Decoration.line({ class: `cm-df-conflict-${kind}` });
const LINES = { mark: lineOf("mark"), ours: lineOf("ours"), base: lineOf("base"), theirs: lineOf("theirs") };

function decorate(state: EditorState, conflicts: Conflict[], texts: ConflictTexts | null): DecorationSet {
  const { doc } = state;
  const ranges: Range<Decoration>[] = [];
  for (const conflict of conflicts) {
    if (texts) ranges.push(Decoration.widget({ widget: new Buttons(texts), block: true, side: -1 }).range(conflict.from));
    let kind: keyof typeof LINES = "ours";
    for (let line = doc.lineAt(conflict.from); ; line = doc.line(line.number + 1)) {
      if (line.from === conflict.base) kind = "base";
      if (line.from === conflict.middle) kind = "theirs";
      const marker = [conflict.from, conflict.base, conflict.middle, conflict.end].includes(line.from);
      ranges.push(LINES[marker ? "mark" : kind].range(line.from));
      if (line.from >= conflict.end) break;
    }
  }
  return Decoration.set(ranges, true);
}

/** The words of an editor's buttons; none where the text cannot be changed. */
const buttonTexts = Facet.define<ConflictTexts, ConflictTexts | null>({ combine: (all) => all[0] ?? null });

const conflictField: StateField<Shown> = StateField.define<Shown>({
  create(state) {
    const conflicts = findConflicts(state.doc);
    return { conflicts, decorations: decorate(state, conflicts, state.facet(buttonTexts)) };
  },
  update(value, transaction) {
    if (!transaction.docChanged) return value;
    // Without a conflict only a change that touches a marker line can make one.
    if (value.conflicts.length === 0) {
      const { doc } = transaction.state;
      let touched = false;
      transaction.changes.iterChangedRanges((_from, _to, from, to) => {
        const last = doc.lineAt(to).number;
        for (let n = doc.lineAt(from).number; !touched && n <= last; n += 1) touched = isMarker(doc.line(n).text);
      });
      if (!touched) return value;
    }
    const conflicts = findConflicts(transaction.state.doc);
    return { conflicts, decorations: decorate(transaction.state, conflicts, transaction.state.facet(buttonTexts)) };
  },
  provide: (field) => EditorView.decorations.from(field, (shown) => shown.decorations),
});

const mix = (color: string) => ({ backgroundColor: `color-mix(in srgb, var(${color}) 12%, transparent)` });

const conflictTheme = EditorView.theme({
  ".cm-df-conflict-ours": mix("--df-success"),
  ".cm-df-conflict-theirs": mix("--df-info"),
  ".cm-df-conflict-base": mix("--df-fg-subtle"),
  ".cm-df-conflict-mark": { color: "var(--df-fg-muted)", backgroundColor: "var(--df-active)" },
  ".cm-df-conflict-bar": { display: "flex", gap: "4px", padding: "2px 6px", fontFamily: "var(--font-sans)" },
  ".cm-df-conflict-bar button": {
    border: "none",
    borderRadius: "4px",
    padding: "1px 6px",
    background: "none",
    color: "var(--df-primary)",
    fontSize: "11px",
    cursor: "default",
  },
  ".cm-df-conflict-bar button:hover": { backgroundColor: "var(--df-hover)" },
});

/** Shows the conflicts of the text, with buttons to resolve them when there are `texts`. */
export function conflicts(texts: ConflictTexts | null): Extension {
  return [texts ? buttonTexts.of(texts) : [], conflictField, conflictTheme];
}
