// The strip right of the text that stands for the whole file: where its problems, the lines
// changed since the file's base, its notes (TODO) and what the search finds are. A click leads
// there.

import { forEachDiagnostic, setDiagnosticsEffect } from "@codemirror/lint";
import { getSearchQuery, searchPanelOpen, setSearchQuery } from "@codemirror/search";
import type { EditorState, Extension } from "@codemirror/state";
import { EditorView, ViewPlugin, type ViewUpdate } from "@codemirror/view";

import { trackedChanges } from "./changeMarkers.ts";
import { todoNotesOf } from "./todoNotes.ts";

/** How wide the strip is. */
export const WIDTH = 12;
/** The least height of a mark, and how near a click must be to one, in pixels. */
const LEAST = 3;
const NEAR = 4;
/** The most places of a search that are marked, and the longest text that is searched. */
const HITS = 5000;
const LONGEST = 5_000_000;
/** How long after the last change of the text or the search it is searched. */
const SEARCHED_AFTER = 120;

/** The changes have a lane of their own; in the other, later kinds cover earlier ones. */
const KINDS = ["added", "modified", "deleted", "note", "search", "info", "warning", "error"] as const;
export type MarkKind = (typeof KINDS)[number];

/** A stretch of the text that is marked. */
export interface OverviewMark {
  kind: MarkKind;
  from: number;
  to: number;
}

/** Where the search of `state` finds something; nothing while its panel is closed. */
export function searchHits(state: EditorState): OverviewMark[] {
  const query = getSearchQuery(state);
  if (!searchPanelOpen(state) || !query.valid || state.doc.length > LONGEST) return [];
  const found: OverviewMark[] = [];
  const cursor = query.getCursor(state);
  for (let next = cursor.next(); !next.done && found.length < HITS; next = cursor.next()) {
    found.push({ kind: "search", from: next.value.from, to: next.value.to });
  }
  return found;
}

/** The problems, changes and notes of `state`. */
export function stateMarks(state: EditorState): OverviewMark[] {
  const found: OverviewMark[] = [];
  const { doc } = state;
  for (const change of trackedChanges(state) ?? []) {
    const first = doc.line(Math.min(change.from + 1, doc.lines));
    const last = change.kind === "deleted" ? first : doc.line(Math.max(first.number, Math.min(change.to, doc.lines)));
    found.push({ kind: change.kind, from: first.from, to: change.kind === "deleted" ? first.from : last.to });
  }
  for (const { from, to } of todoNotesOf(state)) found.push({ kind: "note", from, to });
  forEachDiagnostic(state, (problem, from, to) => {
    // Hints are no problems.
    if (problem.severity !== "hint") found.push({ kind: problem.severity, from, to });
  });
  return found;
}

/** A mark as drawn: pixels from the top of the strip, and the place it leads to. */
export interface OverviewBar {
  kind: MarkKind;
  top: number;
  bottom: number;
  at: number;
}

/** The bars of `marks` on a strip `height` pixels high, in the order they are drawn; `place`
 * says which part of the strip a stretch of the text is, from 0 to 1. Those of a kind that
 * touch are one, so that there are never more than there is room for. */
export function barsOf(marks: readonly OverviewMark[], height: number, place: (mark: OverviewMark) => [number, number]): OverviewBar[] {
  const kinds = new Map<MarkKind, OverviewBar[]>(KINDS.map((kind) => [kind, []]));
  for (const mark of [...marks].sort((a, b) => a.from - b.from)) {
    const [start, end] = place(mark);
    const top = Math.max(0, Math.min(Math.round(start * height), height - LEAST));
    const bottom = Math.min(height, Math.max(top + LEAST, Math.round(end * height)));
    const bars = kinds.get(mark.kind)!;
    const last = bars.at(-1);
    if (last && top <= last.bottom) last.bottom = Math.max(last.bottom, bottom);
    else bars.push({ kind: mark.kind, top, bottom, at: mark.from });
  }
  return [...kinds.values()].flat();
}

/** The bar a click at `y` means: the one on top there, else the nearest. */
export function barAt(bars: readonly OverviewBar[], y: number): OverviewBar | undefined {
  const away = (bar: OverviewBar) => Math.max(bar.top - y, y - bar.bottom, 0);
  let found: OverviewBar | undefined;
  for (const bar of bars) if (away(bar) <= NEAR && (!found || away(bar) <= away(found))) found = bar;
  return found;
}

interface Measured {
  top: number;
  height: number;
  bars: OverviewBar[] | null;
}

class Overview {
  readonly view: EditorView;
  readonly strip = document.createElement("div");
  marks: OverviewMark[];
  hits: OverviewMark[] = [];
  bars: OverviewBar[] = [];
  /** What the bars were placed by, to leave them alone while the text only scrolls. */
  placed = "";
  timer: ReturnType<typeof setTimeout> | undefined;

  constructor(view: EditorView) {
    this.view = view;
    this.marks = stateMarks(view.state);
    this.strip.className = "cm-df-overview";
    // The same is in the gutter, on the text and in the list of problems.
    this.strip.setAttribute("aria-hidden", "true");
    this.strip.addEventListener("mousedown", this.jump);
    view.dom.append(this.strip);
    if (searchPanelOpen(view.state)) this.search();
    this.look();
  }

  update(update: ViewUpdate): void {
    const { startState: before, state } = update;
    const told = update.transactions.some((transaction) => transaction.effects.some((effect) => effect.is(setDiagnosticsEffect)));
    if (update.docChanged || told || trackedChanges(before) !== trackedChanges(state) || todoNotesOf(before) !== todoNotesOf(state)) {
      this.marks = stateMarks(state);
      this.placed = "";
    }
    if (update.docChanged && this.hits.length > 0) {
      this.hits = this.hits.map((hit) => ({ ...hit, from: update.changes.mapPos(hit.from), to: update.changes.mapPos(hit.to) }));
    }
    const asked = update.transactions.some((transaction) => transaction.effects.some((effect) => effect.is(setSearchQuery)));
    if (searchPanelOpen(before) !== searchPanelOpen(state) || (searchPanelOpen(state) && (asked || update.docChanged))) this.search();
    if (this.placed === "" || update.geometryChanged) this.look();
  }

  search(): void {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => {
      this.hits = searchHits(this.view.state);
      this.placed = "";
      this.look();
    }, SEARCHED_AFTER);
  }

  look(): void {
    this.view.requestMeasure({ key: this, read: () => this.read(), write: (found) => this.write(found) });
  }

  read(): Measured {
    const { view } = this;
    const { scrollDOM } = view;
    const height = scrollDOM.clientHeight;
    const { top: above, bottom: below } = view.documentPadding;
    // A short text does not fill the strip: its marks are beside their lines.
    const whole = Math.max(view.contentHeight + above + below, height);
    const placed = `${height} ${whole}`;
    if (placed === this.placed || height === 0) return { top: scrollDOM.offsetTop, height, bars: null };
    this.placed = placed;
    const { length } = view.state.doc;
    const at = (pos: number) => view.lineBlockAt(Math.min(pos, length));
    const bars = barsOf([...this.marks, ...this.hits], height, ({ kind, from, to }) => {
      const start = (at(from).top + above) / whole;
      return [start, kind === "deleted" ? start : (at(to).bottom + above) / whole];
    });
    return { top: scrollDOM.offsetTop, height, bars };
  }

  write({ top, height, bars }: Measured): void {
    Object.assign(this.strip.style, { top: `${top}px`, height: `${height}px` });
    if (!bars) return;
    this.bars = bars;
    this.strip.replaceChildren(
      ...bars.map((bar) => {
        const mark = document.createElement("div");
        mark.className = `cm-df-overview-${bar.kind}`;
        Object.assign(mark.style, { top: `${bar.top}px`, height: `${bar.bottom - bar.top}px` });
        return mark;
      }),
    );
  }

  readonly jump = (event: MouseEvent) => {
    if (event.button !== 0) return;
    event.preventDefault();
    const { view } = this;
    const box = this.strip.getBoundingClientRect();
    const y = event.clientY - box.top;
    const bar = barAt(this.bars, y);
    if (bar) {
      const anchor = Math.min(bar.at, view.state.doc.length);
      view.dispatch({ selection: { anchor }, effects: EditorView.scrollIntoView(anchor, { y: "center" }) });
    } else {
      const { scrollHeight, clientHeight } = view.scrollDOM;
      view.scrollDOM.scrollTop = (y / box.height) * scrollHeight - clientHeight / 2;
    }
    view.focus();
  };

  destroy(): void {
    clearTimeout(this.timer);
    this.strip.remove();
  }
}

const overviewTheme = EditorView.theme({
  ".cm-scroller": { marginRight: `${WIDTH}px` },
  ".cm-df-overview": { position: "absolute", right: "0", width: `${WIDTH}px`, overflow: "hidden", cursor: "pointer" },
  ".cm-df-overview > div": { position: "absolute", left: "4px", right: "1px", borderRadius: "1px" },
  ".cm-df-overview > .cm-df-overview-added": { left: "0", right: "auto", width: "3px", backgroundColor: "var(--df-success)" },
  ".cm-df-overview > .cm-df-overview-modified": { left: "0", right: "auto", width: "3px", backgroundColor: "var(--df-info)" },
  ".cm-df-overview > .cm-df-overview-deleted": { left: "0", right: "auto", width: "3px", backgroundColor: "var(--df-fg-subtle)" },
  ".cm-df-overview > .cm-df-overview-note": { backgroundColor: "var(--df-fg-subtle)" },
  ".cm-df-overview > .cm-df-overview-search": { backgroundColor: "color-mix(in srgb, var(--df-primary) 55%, transparent)" },
  ".cm-df-overview > .cm-df-overview-info": { backgroundColor: "var(--df-info)" },
  ".cm-df-overview > .cm-df-overview-warning": { backgroundColor: "var(--df-warning)" },
  ".cm-df-overview > .cm-df-overview-error": { backgroundColor: "var(--df-danger)" },
});

/** Shows where in the file its problems, changes and search results are. */
export function overview(): Extension {
  return [ViewPlugin.fromClass(Overview), overviewTheme];
}
