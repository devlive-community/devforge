// Lines that show how deep the text is indented, the one of the block the cursor is in stronger.
// They are drawn as the background of each line on screen, so nothing is added to the text.

import type { Extension } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, ViewPlugin, type ViewUpdate } from "@codemirror/view";

/** The lines looked at for how a file is indented. */
const LINES = 1000;
/** How far a blank line looks for text around it, and a block for its ends. */
const REACH = 200;
/** More guides than this are not drawn. */
const MOST = 40;

/** The columns the text of a line starts at, null for a blank one. */
export function indentOf(text: string, tabSize: number): number | null {
  let columns = 0;
  for (const char of text) {
    if (char === " ") columns += 1;
    else if (char === "\t") columns += tabSize - (columns % tabSize);
    else return columns;
  }
  return null;
}

/** By how many columns the lines go in: the step seen most often, or `tabSize`. */
export function indentStep(lines: Iterable<string>, tabSize: number): number {
  const seen = new Map<number, number>();
  let before = 0;
  let count = 0;
  for (const line of lines) {
    if (++count > LINES) break;
    if (line.startsWith("\t")) return tabSize;
    const indent = indentOf(line, tabSize);
    // The ` * ` of a comment goes in by one.
    if (indent === null || /^\s*\*/.test(line)) continue;
    const step = indent - before;
    if (step > 1 && step <= 8) seen.set(step, (seen.get(step) ?? 0) + 1);
    before = indent;
  }
  let best = tabSize;
  let most = 0;
  for (const [step, times] of seen) if (times > most || (times === most && step < best)) [best, most] = [step, times];
  return best;
}

/** The text of line `number`, counted from 1; null outside the text. */
export type LineAt = (number: number) => string | null;

/** How many guides line `number` has. A blank line has those of the block it is in. */
export function guidesOf(lineAt: LineAt, number: number, step: number, tabSize: number): number {
  const own = indentOf(lineAt(number) ?? "", tabSize);
  if (own !== null) return Math.min(Math.ceil(own / step), MOST);
  const near = (way: 1 | -1): { indent: number; text: string } | null => {
    for (let at = number + way; Math.abs(at - number) <= REACH; at += way) {
      const text = lineAt(at);
      if (text === null) return null;
      const indent = indentOf(text, tabSize);
      if (indent !== null) return { indent, text };
    }
    return null;
  };
  const before = near(-1);
  const after = near(1);
  if (!before || !after) return 0;
  const lower = Math.min(before.indent, after.indent);
  // Just inside a block: after its first line, or before the bracket that ends it.
  const inside = before.indent < after.indent || (before.indent > after.indent && /^\s*[)\]}]/.test(after.text));
  return Math.min(Math.ceil(lower / step) + (inside ? 1 : 0), MOST);
}

/** The guide of the block line `number` is in or begins, and the lines it runs along; null at the outside. */
export function activeGuide(guides: (number: number) => number, number: number, lines: number): { guide: number; from: number; to: number } | null {
  const own = guides(number);
  // The first line of a block stands for what is in it, and so does its last.
  const depth = number < lines && guides(number + 1) > own ? own + 1 : number > 1 && guides(number - 1) > own ? own + 1 : own;
  if (depth === 0) return null;
  let from = number;
  let to = number;
  while (from > 1 && number - from < REACH && guides(from - 1) >= depth) from -= 1;
  while (to < lines && to - number < REACH && guides(to + 1) >= depth) to += 1;
  if (guides(from) < depth) from += 1;
  if (guides(to) < depth) to -= 1;
  return { guide: depth - 1, from, to };
}

const made = new Map<string, Decoration>();
function lineWith(count: number, active: number | null, step: number): Decoration {
  const key = `${count}/${active}/${step}`;
  let found = made.get(key);
  if (!found) {
    const at = active === null ? "" : `;--df-guide-active:calc(${active * step} * 1ch)`;
    found = Decoration.line({
      class: active === null ? "cm-df-guides" : "cm-df-guides cm-df-guides-active",
      attributes: { style: `--df-guide-step:calc(${step} * 1ch);--df-guides:${count}${at}` },
    });
    made.set(key, found);
  }
  return found;
}

class Guides {
  decorations: DecorationSet;
  #step: number;

  constructor(view: EditorView) {
    this.#step = this.#measure(view);
    this.decorations = this.#build(view);
  }

  update(update: ViewUpdate): void {
    // A file that was empty tells how it is indented only later.
    if (update.docChanged && update.startState.doc.lines < 20) this.#step = this.#measure(update.view);
    if (update.docChanged || update.viewportChanged || update.selectionSet) this.decorations = this.#build(update.view);
  }

  #measure(view: EditorView): number {
    return indentStep(view.state.doc.iterLines(), view.state.tabSize);
  }

  #build(view: EditorView): DecorationSet {
    const { doc, tabSize, selection } = view.state;
    const known = new Map<number, number>();
    const lineAt: LineAt = (number) => (number < 1 || number > doc.lines ? null : doc.line(number).text);
    const guides = (number: number) => {
      let count = known.get(number);
      if (count === undefined) known.set(number, (count = guidesOf(lineAt, number, this.#step, tabSize)));
      return count;
    };
    const active = activeGuide(guides, doc.lineAt(selection.main.head).number, doc.lines);
    const marks = [];
    for (const { from, to } of view.visibleRanges) {
      for (let at = from; at <= to; ) {
        const line = doc.lineAt(at);
        const count = guides(line.number);
        const isActive = active && line.number >= active.from && line.number <= active.to;
        if (count > 0) marks.push(lineWith(count, isActive ? active.guide : null, this.#step).range(line.from));
        at = line.to + 1;
      }
    }
    return Decoration.set(marks, true);
  }
}

export function indentGuides(): Extension {
  const lines = "repeating-linear-gradient(to right, var(--df-border) 0 1px, transparent 1px var(--df-guide-step))";
  return [
    ViewPlugin.fromClass(Guides, { decorations: (plugin) => plugin.decorations }),
    EditorView.baseTheme({
      ".cm-df-guides": {
        backgroundImage: lines,
        backgroundSize: "calc(var(--df-guides) * var(--df-guide-step)) 100%",
        backgroundRepeat: "no-repeat",
        backgroundOrigin: "content-box",
      },
      ".cm-df-guides-active": {
        backgroundImage: `linear-gradient(var(--df-fg-subtle), var(--df-fg-subtle)), ${lines}`,
        backgroundSize: "1px 100%, calc(var(--df-guides) * var(--df-guide-step)) 100%",
        backgroundPosition: "var(--df-guide-active) 0, 0 0",
      },
    }),
  ];
}
