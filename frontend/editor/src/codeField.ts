// A small code editor over a text of its own, for places that are not files: a console, a
// query. Its colors and completions come from whoever makes it.

import { autocompletion, closeBrackets, closeBracketsKeymap, completionKeymap, type CompletionContext, type CompletionResult } from "@codemirror/autocomplete";
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { bracketMatching } from "@codemirror/language";
import { setDiagnostics } from "@codemirror/lint";
import { Compartment, EditorState, Prec, StateEffect, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, drawSelection, keymap, placeholder } from "@codemirror/view";

import { completionIconTheme, completionIcons } from "./completionIcon.ts";
import { highlightClass } from "./decorations.ts";
import { theme } from "./editor.ts";
import { completionResult, definitionKey } from "./language.ts";
import { highlightList, type StyleSpans } from "./structure.ts";
import { textmateHighlighting } from "./textmate/highlight.ts";
import type { Registry } from "./textmate/tokenizer.ts";

/** One completion: `insert` replaces `[from, to)`, in UTF-16 of the text it was asked about. */
export interface FieldCompletion {
  label: string;
  insert: string;
  from: number;
  to: number;
  kind?: string;
  detail?: string;
}

/** A mistake in `[from, to)` of the text, in UTF-16. */
export interface FieldProblem {
  from: number;
  to: number;
  severity: "error" | "warning" | "info";
  text: string;
}

export interface CodeFieldOptions {
  text: string;
  /** What screen readers call it. */
  label: string;
  placeholder?: string;
  /** Characters that ask for completions as they are typed, besides words. */
  triggers?: string[];
  onChange(text: string): void;
  /** Mod-Enter, with the text selected (empty when none is). */
  onSubmit?(selected: string): void;
  /** The colors of `text`. A failure leaves those there are. */
  highlight?(text: string): Promise<StyleSpans[]>;
  /** What can be written at `offset` of `text`. */
  complete?(text: string, offset: number): Promise<FieldCompletion[]>;
  /** F12, or a click with Mod: go to where what is at `offset` is defined. */
  onDefinition?(offset: number): void;
}

export interface CodeField {
  view: EditorView;
  /** The text selected; empty when none is. */
  selected(): string;
  /** Shows `text` unless it is shown already. */
  setText(text: string): void;
  /** Colors the text with a grammar; without one it is left as `highlight` has it. */
  setGrammar(grammar: { registry: Registry; scopeName: string } | null): void;
  /** Marks `problems`, instead of those marked before. */
  setProblems(problems: FieldProblem[]): void;
  /** Selects `[from, to)`, shows it and takes the focus. */
  select(from: number, to: number): void;
  focus(): void;
  destroy(): void;
}

/** How long typing pauses before the text is colored again. */
const PAUSE_MS = 80;
const WORD = /[\p{L}\p{N}_$]+$/u;

const setColors = StateEffect.define<DecorationSet>();

const colors = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(value, transaction) {
    let next = value.map(transaction.changes);
    for (const effect of transaction.effects) if (effect.is(setColors)) next = effect.value;
    return next;
  },
  provide: (field) => EditorView.decorations.from(field),
});

/** The marks of `styles` that fit a text of `length`. */
export function colorMarks(styles: StyleSpans[], length: number): DecorationSet {
  return Decoration.set(
    highlightList(styles)
      .filter((h) => h.from < h.to && h.to <= length)
      .map((h) => Decoration.mark({ class: highlightClass(h.style) }).range(h.from, h.to)),
    true,
  );
}

/** The list CodeMirror shows for `items`, asked at `offset`. */
export function fieldCompletions(items: FieldCompletion[], offset: number): CompletionResult | null {
  const full = items.map((item) => ({ ...item, sort: "", filter: item.label, deprecated: false }));
  return completionResult({ version: 0, items: full, incomplete: false }, offset);
}

/** `[from, to)` within `text`; an empty one takes in the character before or after it, to be seen. */
export function visibleRange(text: string, from: number, to: number): { from: number; to: number } {
  const start = Math.min(from, text.length);
  const end = Math.min(Math.max(from, to), text.length);
  if (start < end) return { from: start, to: end };
  if (start > 0 && text[start - 1] !== "\n") return { from: start - 1, to: start };
  return { from: start, to: start < text.length && text[start] !== "\n" ? start + 1 : start };
}

export function createCodeField(parent: HTMLElement, options: CodeFieldOptions): CodeField {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let gone = false;
  const selected = (state: EditorState) => state.sliceDoc(state.selection.main.from, state.selection.main.to);
  const color = () => {
    if (!options.highlight) return;
    const asked = view.state.doc;
    options.highlight(asked.toString()).then(
      (styles) => {
        // An answer about a text since changed is dropped: another is on its way.
        if (!gone && view.state.doc.eq(asked)) view.dispatch({ effects: setColors.of(colorMarks(styles, asked.length)) });
      },
      () => {},
    );
  };
  const source = async (context: CompletionContext): Promise<CompletionResult | null> => {
    if (!options.complete) return null;
    const before = context.state.sliceDoc(Math.max(0, context.pos - 1), context.pos);
    if (!context.explicit && !options.triggers?.includes(before) && !context.matchBefore(WORD)) return null;
    try {
      const items = await options.complete(context.state.doc.toString(), context.pos);
      return context.aborted ? null : fieldCompletions(items, context.pos);
    } catch {
      return null;
    }
  };
  const grammars = new Compartment();
  const view = new EditorView({
    parent,
    state: EditorState.create({
      doc: options.text,
      extensions: [
        // Before the default keys: Mod-Enter would add a line.
        Prec.high(
          keymap.of([
            {
              key: "Mod-Enter",
              run: (at) => {
                if (!options.onSubmit) return false;
                options.onSubmit(selected(at.state));
                return true;
              },
            },
            {
              key: "F12",
              run: (at) => {
                if (!options.onDefinition) return false;
                options.onDefinition(at.state.selection.main.head);
                return true;
              },
            },
          ]),
        ),
        EditorView.domEventHandlers({
          mousedown(event, at) {
            if (!options.onDefinition || event.button !== 0 || !definitionKey(event)) return false;
            const offset = at.posAtCoords({ x: event.clientX, y: event.clientY });
            if (offset === null || !at.state.wordAt(offset)) return false;
            event.preventDefault();
            options.onDefinition(offset);
            return true;
          },
        }),
        history(),
        drawSelection(),
        bracketMatching(),
        closeBrackets(),
        autocompletion({ override: [source], icons: false, addToOptions: completionIcons(undefined), maxRenderedOptions: 200 }),
        completionIconTheme,
        keymap.of([...closeBracketsKeymap, ...completionKeymap, ...historyKeymap, ...defaultKeymap, indentWithTab]),
        EditorView.lineWrapping,
        EditorView.contentAttributes.of({ "aria-label": options.label, spellcheck: "false" }),
        options.placeholder ? placeholder(options.placeholder) : [],
        colors,
        grammars.of([]),
        theme,
        EditorView.theme({ "&": { fontSize: "12px" }, ".cm-line": { padding: "0 8px" }, ".cm-placeholder": { color: "var(--df-fg-subtle)" } }),
        EditorView.updateListener.of((update) => {
          if (!update.docChanged) return;
          options.onChange(update.state.doc.toString());
          clearTimeout(timer);
          timer = setTimeout(color, PAUSE_MS);
        }),
      ],
    }),
  });
  color();
  return {
    view,
    selected: () => selected(view.state),
    setText(text) {
      if (text !== view.state.doc.toString()) view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: text } });
    },
    setGrammar(grammar) {
      view.dispatch({ effects: grammars.reconfigure(grammar ? textmateHighlighting(grammar.registry, grammar.scopeName) : []) });
    },
    setProblems(problems) {
      const now = view.state.doc.toString();
      const marks = problems.map(({ severity, text, ...at }) => ({ ...visibleRange(now, at.from, at.to), severity, message: text }));
      view.dispatch(setDiagnostics(view.state, marks));
    },
    select(from, to) {
      const { length } = view.state.doc;
      view.dispatch({ selection: { anchor: Math.min(from, length), head: Math.min(to, length) }, scrollIntoView: true });
      view.focus();
    },
    focus: () => view.focus(),
    destroy() {
      gone = true;
      clearTimeout(timer);
      view.destroy();
    },
  };
}
