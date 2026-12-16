// Live templates: an abbreviation (`sout`, `fori`) that expands into code with fields to fill
// in. The core says which templates apply where; they are offered in the completion list, and
// Tab right after a whole abbreviation expands it. In the code, Tab and Shift-Tab move between
// the fields, and Escape or moving out of them leaves them.

import { type Completion, type CompletionContext, type CompletionResult, snippet } from "@codemirror/autocomplete";
import { indentMore } from "@codemirror/commands";
import type { EditorState } from "@codemirror/state";
import type { EditorView } from "@codemirror/view";

import type { DocumentSync } from "./sync.ts";

/** A template that applies where it was asked for. */
export interface TemplateItem {
  abbreviation: string;
  /** Translated. */
  description: string;
  /** In the editor's snippet syntax (`${1:i}`, `${0}`). */
  snippet: string;
}

export interface TemplatesAt {
  version: number;
  /** The word the templates replace. */
  from: number;
  to: number;
  items: TemplateItem[];
}

/** The document's templates. */
export interface TemplateProvider {
  /** Every abbreviation of the file's templates, kept current by the page. */
  words(): ReadonlySet<string>;
  /** The templates whose abbreviation starts with the word before `offset`, or is it if `exact`. */
  at(version: number, offset: number, exact: boolean): Promise<TemplatesAt>;
}

const WORD = /[\p{L}\p{N}_]+$/u;
const WORD_CHAR = /^[\p{L}\p{N}_]/u;

/**
 * The abbreviation ending at the cursor that Tab expands: a whole word of `words`, not after a
 * `.` (a member) nor followed by more of a word.
 */
export function abbreviationAt(before: string, after: string, words: ReadonlySet<string>): string | null {
  const word = WORD.exec(before)?.[0];
  if (!word || !words.has(word)) return null;
  if (before.slice(0, -word.length).endsWith(".")) return null;
  if (WORD_CHAR.test(after)) return null;
  return word;
}

/** Whether some abbreviation starts with `typed`, ignoring case. */
export function someStartWith(words: ReadonlySet<string>, typed: string): boolean {
  const lower = typed.toLowerCase();
  for (const word of words) if (word.toLowerCase().startsWith(lower)) return true;
  return false;
}

/** The completion options for templates. */
export function templateOptions(items: TemplateItem[]): Completion[] {
  return items.map((item) => ({
    label: item.abbreviation,
    detail: item.description,
    type: "keyword",
    // Below what the language suggests for the same text.
    boost: -1,
    apply: snippet(item.snippet),
  }));
}

/** Templates in the completion list. */
export function templateSource(provider: () => TemplateProvider | undefined, settled: () => Promise<number | null>) {
  return async (context: CompletionContext): Promise<CompletionResult | null> => {
    const templates = provider();
    if (!templates) return null;
    const word = context.matchBefore(WORD);
    if (!word || word.from === word.to) return null;
    if (context.state.sliceDoc(word.from - 1, word.from) === ".") return null;
    if (!someStartWith(templates.words(), word.text)) return null;
    const version = await settled();
    if (version === null || context.aborted) return null;
    try {
      const answer = await templates.at(version, context.pos, false);
      if (context.aborted || answer.version !== version || answer.items.length === 0) return null;
      return { from: answer.from, options: templateOptions(answer.items), validFor: /^[\p{L}\p{N}_]*$/u };
    } catch {
      return null;
    }
  };
}

/** Tab after an abbreviation: expands its template where one applies, else indents as Tab does. */
export function expandTemplate(
  provider: () => TemplateProvider | undefined,
  sync: DocumentSync,
  settled: () => Promise<number | null>,
  onError: (reason: unknown) => void,
) {
  return (view: EditorView): boolean => {
    const templates = provider();
    if (!templates) return false;
    const state: EditorState = view.state;
    const range = state.selection.main;
    if (state.selection.ranges.length !== 1 || !range.empty) return false;
    const line = state.doc.lineAt(range.head);
    const before = line.text.slice(0, range.head - line.from);
    const after = line.text.slice(range.head - line.from);
    if (abbreviationAt(before, after, templates.words()) === null) return false;
    const doc = state.doc;
    void (async () => {
      const version = await settled();
      const answer = version === null ? null : await templates.at(version, range.head, true);
      // Typed on meanwhile: the Tab is late.
      if (view.state.doc !== doc) return;
      const item = answer && answer.version === version && sync.version === version ? answer.items[0] : undefined;
      if (item && answer) snippet(item.snippet)(view, null, answer.from, answer.to);
      else indentMore(view);
    })().catch((reason: unknown) => {
      if (view.state.doc === doc) indentMore(view);
      onError(reason);
    });
    return true;
  };
}
