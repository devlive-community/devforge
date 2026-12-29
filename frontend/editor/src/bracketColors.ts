// Brackets colored by how deep they are, both of a pair alike. They are found by a plain reading
// of the text that passes over strings and comments, so it works for every language of code.

import { type EditorState, type Extension, RangeSetBuilder, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, ViewPlugin, type ViewUpdate } from "@codemirror/view";

/** Longer texts keep plain brackets: they are read again after each change. */
const MAX_TEXT = 500_000;
/** How many colors there are before they start again. */
const COLORS = 3;

export interface CommentTokens {
  line?: string;
  block?: { open: string; close: string };
}

/** The brackets that have a partner, in order: positions, and how deep each is, from 0. */
export interface Brackets {
  at: number[];
  depth: number[];
}

const NONE: Brackets = { at: [], depth: [] };
const PARTNER: Record<string, string> = { ")": "(", "]": "[", "}": "{" };

/** Where a string that starts at `from` ends, just after its quote; null when it is no string. */
function stringEnd(text: string, from: number): number | null {
  const quote = text[from] as string;
  // A lifetime of Rust: `<'a`, `&'a` or `'a>`.
  const name = quote === "'" ? /^'\w+(?!['\w])(>?)/.exec(text.slice(from, from + 40)) : null;
  if (name && (name[1] || "<&".includes(text[from - 1] ?? " "))) return null;
  if (text.startsWith(quote.repeat(3), from)) {
    const end = text.indexOf(quote.repeat(3), from + 3);
    return end < 0 ? null : end + 3;
  }
  for (let at = from + 1; at < text.length; at += 1) {
    const char = text[at];
    if (char === "\\") at += 1;
    else if (char === quote) return at + 1;
    // Only a template goes on; an apostrophe is no string.
    else if (char === "\n" && quote !== "`") return null;
  }
  return null;
}

/** The brackets of `text` that belong together. One without a partner does not count for the others. */
export function bracketsOf(text: string, comments: CommentTokens): Brackets {
  const found: { at: number; depth: number }[] = [];
  const open: { char: string; at: number; index: number }[] = [];
  for (let at = 0; at < text.length; at += 1) {
    const char = text[at] as string;
    if (comments.line && text.startsWith(comments.line, at)) {
      const end = text.indexOf("\n", at);
      if (end < 0) break;
      at = end;
    } else if (comments.block && text.startsWith(comments.block.open, at)) {
      const end = text.indexOf(comments.block.close, at + comments.block.open.length);
      if (end < 0) break;
      at = end + comments.block.close.length - 1;
    } else if (char === '"' || char === "'" || char === "`") {
      at = (stringEnd(text, at) ?? at + 1) - 1;
    } else if (char === "(" || char === "[" || char === "{") {
      open.push({ char, at, index: found.length });
      found.push({ at, depth: -1 });
    } else if (char in PARTNER) {
      let partner = open.length - 1;
      while (partner >= 0 && open[partner]?.char !== PARTNER[char]) partner -= 1;
      const opened = open[partner];
      if (!opened) continue;
      open.length = partner;
      (found[opened.index] as { depth: number }).depth = partner;
      found.push({ at, depth: partner });
    }
  }
  const paired = found.filter((bracket) => bracket.depth >= 0);
  return { at: paired.map((bracket) => bracket.at), depth: paired.map((bracket) => bracket.depth) };
}

function read(state: EditorState): Brackets {
  const [comments] = state.languageDataAt<CommentTokens>("commentTokens", 0);
  // Without comments it is a text, not code.
  return comments && state.doc.length <= MAX_TEXT ? bracketsOf(state.doc.toString(), comments) : NONE;
}

const brackets = StateField.define<Brackets>({
  create: read,
  update: (value, transaction) => (transaction.docChanged || transaction.reconfigured ? read(transaction.state) : value),
});

const marks = Array.from({ length: COLORS }, (_, color) => Decoration.mark({ class: `cm-df-bracket-${color}` }));

function shown(view: EditorView): DecorationSet {
  const { at, depth } = view.state.field(brackets);
  const builder = new RangeSetBuilder<Decoration>();
  for (const { from, to } of view.visibleRanges) {
    let low = 0;
    let high = at.length;
    while (low < high) {
      const middle = (low + high) >> 1;
      if ((at[middle] as number) < from) low = middle + 1;
      else high = middle;
    }
    for (let i = low; i < at.length && (at[i] as number) < to; i += 1) {
      const place = at[i] as number;
      builder.add(place, place + 1, marks[(depth[i] as number) % COLORS] as Decoration);
    }
  }
  return builder.finish();
}

export function bracketColors(): Extension {
  return [
    brackets,
    ViewPlugin.define(
      (view) => {
        const plugin = {
          decorations: shown(view),
          update(update: ViewUpdate) {
            if (update.viewportChanged || update.startState.field(brackets, false) !== update.state.field(brackets)) plugin.decorations = shown(update.view);
          },
        };
        return plugin;
      },
      { decorations: (plugin) => plugin.decorations },
    ),
    EditorView.baseTheme({
      ".cm-df-bracket-0, .cm-df-bracket-0 span": { color: "var(--df-syntax-function)" },
      ".cm-df-bracket-1, .cm-df-bracket-1 span": { color: "var(--df-syntax-keyword)" },
      ".cm-df-bracket-2, .cm-df-bracket-2 span": { color: "var(--df-syntax-number)" },
    }),
  ];
}
