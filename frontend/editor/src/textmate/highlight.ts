// Grammar highlighting in the editor, for languages without a language service.
//
// The state every line ends in is cached. Work runs in short slices between frames, from the
// first line whose state is unknown down to a little past the visible lines, so a huge file
// stays responsive and is colored where the user looks first. An edit invalidates states from
// the changed line on; re-tokenizing stops as soon as a line ends in the state it ended in
// before, since nothing below can change. Only visible lines get decorations.

import { type Extension, RangeSetBuilder, StateEffect, type Text } from "@codemirror/state";
import { Decoration, type DecorationSet, type EditorView, ViewPlugin, type ViewUpdate } from "@codemirror/view";

import { highlightClass } from "../decorations.ts";
import { styleOf } from "./styles.ts";
import { type LineState, type Registry, sameState } from "./tokenizer.ts";

/** Milliseconds of tokenizing per slice. */
const SLICE_MS = 6;
/** Milliseconds the first screen may take before it shows plain. */
const FIRST_PAINT_MS = 30;
/** Lines past the visible ones tokenized ahead. */
const LOOKAHEAD = 200;
/** Lines longer than this are left plain: tokenizing them costs more than it is worth. */
const MAX_LINE = 20_000;

const refresh = StateEffect.define<null>();

const marks = new Map<string, Decoration>();
function mark(style: string): Decoration {
  let found = marks.get(style);
  if (!found) {
    found = Decoration.mark({ class: highlightClass(style) });
    marks.set(style, found);
  }
  return found;
}

class Highlighter {
  decorations: DecorationSet = Decoration.none;
  readonly #registry: Registry;
  readonly #initial: LineState;
  /** `#states[n]` is the state line `n + 1` ends in; valid for the first `#valid` lines. */
  #states: LineState[] = [];
  #valid = 0;
  #timer: ReturnType<typeof setTimeout> | null = null;
  readonly #view: EditorView;

  constructor(view: EditorView, registry: Registry, initial: LineState) {
    this.#view = view;
    this.#registry = registry;
    this.#initial = initial;
    // The first screen is colored before it is shown, within a budget.
    this.#advance(view.state.doc, this.#lastVisible(view) + LOOKAHEAD, performance.now() + FIRST_PAINT_MS);
    this.decorations = this.#build(view);
    this.#schedule();
  }

  update(update: ViewUpdate): void {
    if (update.docChanged) {
      let first = Number.POSITIVE_INFINITY;
      let lastNew = 0;
      update.changes.iterChangedRanges((fromA, _toA, _fromB, toB) => {
        first = Math.min(first, update.startState.doc.lineAt(fromA).number);
        lastNew = Math.max(lastNew, update.state.doc.lineAt(toB).number);
      });
      // Lines below the last changed one moved by `delta`; their old states may still hold.
      this.#reuse = {
        old: this.#states,
        oldValid: this.#valid,
        delta: update.state.doc.lines - update.startState.doc.lines,
        lastNew,
      };
      this.#states = this.#states.slice(0, Math.max(0, first - 1));
      this.#valid = Math.min(this.#valid, this.#states.length);
    }
    if (update.docChanged || update.viewportChanged || update.transactions.some((t) => t.effects.some((e) => e.is(refresh)))) {
      this.decorations = this.#build(update.view);
      this.#schedule();
    }
  }

  destroy(): void {
    if (this.#timer !== null) clearTimeout(this.#timer);
  }

  /** States from before the last edit that may still hold below it. */
  #reuse: { old: LineState[]; oldValid: number; delta: number; lastNew: number } | null = null;

  #stateBefore(line: number): LineState {
    return line <= 1 ? this.#initial : (this.#states[line - 2] ?? this.#initial);
  }

  #tokenizeLine(doc: Text, number: number, state: LineState) {
    const text = doc.line(number).text;
    if (text.length > MAX_LINE) return { tokens: [], state };
    return this.#registry.tokenizeLine(text, state);
  }

  /** Advances the cached states toward `target`; returns whether it got there. */
  #advance(doc: Text, target: number, deadline: number): boolean {
    const end = Math.min(target, doc.lines);
    while (this.#valid < end) {
      const number = this.#valid + 1;
      const next = this.#tokenizeLine(doc, number, this.#stateBefore(number)).state;
      this.#states[this.#valid] = next;
      this.#valid += 1;
      // Past an edit: if this line ends as it did before, every line below does too.
      const reuse = this.#reuse;
      if (reuse && number >= reuse.lastNew) {
        const oldLine = number - reuse.delta;
        const old = oldLine >= 1 && oldLine <= reuse.oldValid ? reuse.old[oldLine - 1] : undefined;
        if (old && sameState(old, next)) {
          this.#states.length = this.#valid;
          this.#states.push(...reuse.old.slice(oldLine, reuse.oldValid));
          this.#valid = Math.min(this.#states.length, doc.lines);
          this.#reuse = null;
          continue;
        }
        // Too far past the edit to hope for a match.
        if (number > reuse.lastNew + 1000) this.#reuse = null;
      }
      if ((number & 31) === 0 && performance.now() > deadline) return false;
    }
    return this.#valid >= end;
  }

  #lastVisible(view: EditorView): number {
    const ranges = view.visibleRanges;
    const last = ranges[ranges.length - 1];
    return last ? view.state.doc.lineAt(last.to).number : 1;
  }

  #schedule(): void {
    if (this.#timer !== null) return;
    const target = this.#lastVisible(this.#view) + LOOKAHEAD;
    if (this.#valid >= Math.min(target, this.#view.state.doc.lines)) return;
    this.#timer = setTimeout(() => {
      this.#timer = null;
      this.#work();
    }, 0);
  }

  #work(): void {
    const view = this.#view;
    const before = this.#valid;
    const visibleEnd = this.#lastVisible(view);
    this.#advance(view.state.doc, visibleEnd + LOOKAHEAD, performance.now() + SLICE_MS);
    // Redraw only when lines on screen just got the state they start in.
    const firstVisible = view.state.doc.lineAt(view.visibleRanges[0]?.from ?? 0).number;
    if (before < visibleEnd && this.#valid > before && this.#valid >= firstVisible - 1) {
      view.dispatch({ effects: refresh.of(null) });
    } else {
      this.#schedule();
    }
  }

  #build(view: EditorView): DecorationSet {
    const builder = new RangeSetBuilder<Decoration>();
    const doc = view.state.doc;
    for (const { from, to } of view.visibleRanges) {
      let number = doc.lineAt(from).number;
      const last = doc.lineAt(to).number;
      for (; number <= last; number += 1) {
        // Without the state the line starts in, it stays plain until the worker gets there.
        if (number - 1 > this.#valid) break;
        const line = doc.line(number);
        const { tokens } = this.#tokenizeLine(doc, number, this.#stateBefore(number));
        for (const token of tokens) {
          const style = styleOf(token.scopes);
          if (style) builder.add(line.from + token.start, line.from + token.end, mark(style));
        }
      }
    }
    return builder.finish();
  }
}

/** Highlights the document with the grammar `scopeName` from `registry`. */
export function textmateHighlighting(registry: Registry, scopeName: string): Extension {
  const initial = registry.initial(scopeName);
  if (!initial) return [];
  return ViewPlugin.define((view) => new Highlighter(view, registry, initial), {
    decorations: (plugin) => plugin.decorations,
  });
}
