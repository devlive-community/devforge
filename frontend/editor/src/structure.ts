// Language structure from the core (crates/app/devforge-desktop/src/structure.rs): where the
// text folds, which tags pair up and the ranges a selection grows through, as a plugin read
// them for one version of the document. The editor takes them like decoration layers, for the
// version it has confirmed and mapped over typing the core has not seen; CodeMirror then moves
// them with every edit until the next answer.

import { codeFolding, foldGutter, foldService } from "@codemirror/language";
import {
  Annotation,
  type ChangeDesc,
  type ChangeSet,
  EditorSelection,
  type EditorState,
  type Extension,
  StateEffect,
  StateField,
} from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView } from "@codemirror/view";

import type { Highlight, Severity } from "./decorations.ts";

export interface Span {
  from: number;
  to: number;
}

export interface OutlineNode {
  name: string;
  detail: string | null;
  kind: string;
  from: number;
  to: number;
  /** Where its name is, when known: comments may come before it. */
  at?: number;
  children: OutlineNode[];
}

export interface Pair {
  open: Span;
  close: Span;
}

/** A problem whose message is `key` in the messages of `plugin`, else of the structure's plugin. */
export interface StructureDiagnostic {
  from: number;
  to: number;
  severity: Severity;
  key: string;
  params: Record<string, unknown>;
  /** The provider of an injected language whose problem it is. */
  plugin?: string | null;
}

/** The ranges of one highlight style, `spans` a flat `[from, to, from, to, …]`. */
export interface StyleSpans {
  style: string;
  spans: number[];
}

/** What `structure/get` answers. */
export interface StructureParams {
  id: number;
  version: number;
  plugin: string | null;
  folds: Span[];
  /** `null` keeps the one shown until {@link showOutline} brings another. */
  outline: OutlineNode[] | null;
  pairs: Pair[];
  ranges: Span[];
  diagnostics: StructureDiagnostic[];
  /** The colors of the text, when the plugin gives them; `null` leaves the editor's own. */
  highlights: StyleSpans[] | null;
  /** The providers of injected languages whose answers are part of it. */
  injected?: string[];
}

/** What `language/outline` answers. */
export interface OutlineAnswer {
  version: number;
  outline: OutlineNode[];
}

/** The highlights of a structure as a decoration layer lists them. */
export function highlightList(styles: StyleSpans[] | null): Highlight[] {
  const list: Highlight[] = [];
  for (const { style, spans } of styles ?? []) {
    for (let i = 0; i + 1 < spans.length; i += 2) {
      const from = spans[i];
      const to = spans[i + 1];
      if (from !== undefined && to !== undefined) list.push({ from, to, style });
    }
  }
  return list;
}

/** The parts of a structure the editor itself uses, in positions of its current text. */
export interface EditorStructure {
  folds: Span[];
  pairs: Pair[];
  ranges: Span[];
  outline: OutlineNode[];
}

const EMPTY: EditorStructure = { folds: [], pairs: [], ranges: [], outline: [] };

function mapSpan(span: Span, changes: ChangeDesc): Span {
  const from = changes.mapPos(span.from, 1);
  return { from, to: Math.max(from, changes.mapPos(span.to, -1)) };
}

function mapNode(node: OutlineNode, changes: ChangeDesc): OutlineNode {
  const at = node.at === undefined ? {} : { at: changes.mapPos(node.at, 1) };
  return { ...node, ...mapSpan(node, changes), ...at, children: node.children.map((child) => mapNode(child, changes)) };
}

/** `structure` moved over `changes`. */
export function mapStructure(structure: EditorStructure, changes: ChangeDesc): EditorStructure {
  return {
    folds: structure.folds.map((s) => mapSpan(s, changes)).filter((s) => s.from < s.to),
    pairs: structure.pairs.map((p) => ({ open: mapSpan(p.open, changes), close: mapSpan(p.close, changes) })),
    ranges: structure.ranges.map((s) => mapSpan(s, changes)),
    outline: structure.outline.map((n) => mapNode(n, changes)),
  };
}

/** The editor's part of `params`, mapped over the typing the core has not seen (`local`). */
export function editorStructure(params: StructureParams, local: ChangeSet | null): EditorStructure {
  const length = local ? local.length : Number.POSITIVE_INFINITY;
  const inside = (s: Span) => s.from >= 0 && s.from <= s.to && s.to <= length;
  const structure: EditorStructure = {
    folds: params.folds.filter(inside),
    pairs: params.pairs.filter((p) => inside(p.open) && inside(p.close)),
    ranges: params.ranges.filter(inside),
    outline: editorOutline(params.outline ?? [], null, length),
  };
  return local ? mapStructure(structure, local) : structure;
}

/** The nodes inside a text of `length`, mapped over the typing the core has not seen (`local`). */
export function editorOutline(nodes: OutlineNode[], local: ChangeSet | null, length = local?.length ?? Number.POSITIVE_INFINITY): OutlineNode[] {
  return nodes
    .filter((node) => node.from >= 0 && node.from <= node.to && node.to <= length)
    .map((node) => ({ ...node, children: editorOutline(node.children, null, length) }))
    .map((node) => (local ? mapNode(node, local) : node));
}

const setStructure = StateEffect.define<EditorStructure>();

export const structureField = StateField.define<EditorStructure>({
  create: () => EMPTY,
  update(value, transaction) {
    let next = transaction.docChanged ? mapStructure(value, transaction.changes) : value;
    for (const effect of transaction.effects) if (effect.is(setStructure)) next = effect.value;
    return next;
  },
});

/** The structure an editor shows now. */
export function currentStructure(state: EditorState): EditorStructure {
  return state.field(structureField, false) ?? EMPTY;
}

/** Replaces the structure of `view`. */
export function showStructure(view: EditorView, structure: EditorStructure): void {
  view.dispatch({ effects: setStructure.of(structure) });
}

/** Replaces the outline of `view`, the rest of its structure left as it is. */
export function showOutline(view: EditorView, outline: OutlineNode[]): void {
  showStructure(view, { ...currentStructure(view.state), outline });
}

/** Where a jump to `node` goes. */
export function placeOf(node: OutlineNode): number {
  return node.at ?? node.from;
}

/** The outline nodes that hold `pos`, outermost first: where the breadcrumbs say it is. */
export function outlinePath(nodes: OutlineNode[], pos: number): OutlineNode[] {
  const path: OutlineNode[] = [];
  let level = nodes;
  for (;;) {
    const next = level.find((node) => node.from <= pos && pos <= node.to);
    if (!next) return path;
    path.push(next);
    level = next.children;
  }
}

/** Whether two paths name the same nodes at the same places. */
export function samePath(a: OutlineNode[], b: OutlineNode[]): boolean {
  return a.length === b.length && a.every((node, i) => node.name === b[i]?.name && node.from === b[i]?.from && node.kind === b[i]?.kind);
}

/** The fold starting on the line `[lineStart, lineEnd]`, the widest if several do. */
export function foldAt(folds: Span[], lineStart: number, lineEnd: number): Span | null {
  let best: Span | null = null;
  for (const fold of folds) {
    if (fold.from < lineStart || fold.from > lineEnd || fold.to <= lineEnd) continue;
    if (!best || fold.to > best.to) best = fold;
  }
  return best ? { from: lineEnd, to: best.to } : null;
}

/** The pair one of whose names holds `pos`, the innermost if several do. */
export function pairAt(pairs: Pair[], pos: number): Pair | null {
  let best: Pair | null = null;
  for (const pair of pairs) {
    const hit = (s: Span) => s.from <= pos && pos <= s.to;
    if (!hit(pair.open) && !hit(pair.close)) continue;
    if (!best || pair.close.to - pair.open.from < best.close.to - best.open.from) best = pair;
  }
  return best;
}

/** The smallest of `candidates` that holds `[from, to]` and is larger. */
export function grow(candidates: Span[], from: number, to: number): Span | null {
  let best: Span | null = null;
  for (const span of candidates) {
    if (span.from > from || span.to < to || (span.from === from && span.to === to)) continue;
    if (!best || span.to - span.from < best.to - best.from) best = span;
  }
  return best;
}

const matchingTag = Decoration.mark({ class: "cm-df-matchingTag" });

/** The marks of the pair at `head`, without a name whose text was deleted: a mark may not be empty. */
export function pairMarks(pairs: Pair[], head: number): DecorationSet {
  const pair = pairAt(pairs, head);
  const names = pair ? [pair.open, pair.close].filter((name) => name.from < name.to) : [];
  return Decoration.set(
    names.map((name) => matchingTag.range(name.from, name.to)),
    true,
  );
}

const tagMarks = EditorView.decorations.compute([structureField, "selection"], (state): DecorationSet => {
  const selection = state.selection.main;
  if (!selection.empty) return Decoration.none;
  return pairMarks(currentStructure(state).pairs, selection.head);
});

/** Marks selections made by expanding, so shrinking can retrace them. */
const expanding = Annotation.define<boolean>();
const pushSelection = StateEffect.define<Span>();

/** The selections expanding started from, innermost last; any other selection change clears it. */
const expandHistory = StateField.define<Span[]>({
  create: () => [],
  update(value, transaction) {
    if (transaction.annotation(expanding)) {
      const pushed = transaction.effects.filter((e) => e.is(pushSelection)).map((e) => e.value as Span);
      return pushed.length > 0 ? [...value, ...pushed] : value.slice(0, -1);
    }
    return transaction.selection || transaction.docChanged ? [] : value;
  },
});

/** Selects the next larger range around the selection: the word, then what the structure knows (or the line), then everything. */
export function expandSelection(view: EditorView): boolean {
  const { state } = view;
  const { from, to } = state.selection.main;
  const word = state.wordAt(from);
  const line = state.doc.lineAt(from);
  const { ranges } = currentStructure(state);
  const candidates: Span[] = [...ranges, { from: 0, to: state.doc.length }];
  if (word) candidates.push({ from: word.from, to: word.to });
  // Without a structure the line is the step between the word and the whole text.
  if (ranges.length === 0 && line.to >= to) candidates.push({ from: line.from, to: line.to });
  const next = grow(candidates, from, to);
  if (!next) return false;
  view.dispatch({
    selection: EditorSelection.single(next.from, next.to),
    effects: pushSelection.of({ from, to }),
    annotations: expanding.of(true),
    scrollIntoView: true,
  });
  return true;
}

/** Goes back to the selection before the last expanding. */
export function shrinkSelection(view: EditorView): boolean {
  const history = view.state.field(expandHistory, false) ?? [];
  const previous = history[history.length - 1];
  if (!previous) return false;
  view.dispatch({
    selection: EditorSelection.single(previous.from, previous.to),
    annotations: expanding.of(true),
    scrollIntoView: true,
  });
  return true;
}

/** Folding, tag matching and selection expanding over the structure the core sends. */
export function structure(): Extension {
  return [
    structureField,
    expandHistory,
    foldService.of((state, lineStart, lineEnd) => foldAt(currentStructure(state).folds, lineStart, lineEnd)),
    codeFolding({ placeholderText: "…" }),
    // The markers follow a new structure, not only edits.
    foldGutter({ foldingChanged: (update) => update.startState.field(structureField, false) !== update.state.field(structureField, false) }),
    tagMarks,
  ];
}
