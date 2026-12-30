// The first lines of the class, method and so on that the text at the top belongs to stay in
// sight above it while the user scrolls. A click on one goes there. What they are comes from
// the outline of the file, so a file without one has none.

import type { EditorState, Extension } from "@codemirror/state";
import { type DecorationSet, EditorView, type PluginValue, ViewPlugin, type ViewUpdate } from "@codemirror/view";

import { declarationOf } from "./declarations.ts";
import { type OutlineNode, currentStructure, outlinePath } from "./structure.ts";

/** The most lines kept, the outermost. */
const MOST = 4;
/** How far into a node its name is looked for: comments and annotations may come first. */
const FAR = 4000;
/** What the user scrolls with, besides the keys that move the cursor. */
const SCROLLED_BY = ["wheel", "pointerdown", "touchmove"] as const;

/** The lines found, by node; nodes are made anew when the text changes. */
const headers = new WeakMap<OutlineNode, number>();

/** Where the line begins that says what `node` is: the one with its name. */
export function headerOf(state: EditorState, node: OutlineNode): number {
  const known = headers.get(node);
  if (known !== undefined) return known;
  if (node.at !== undefined) return state.doc.lineAt(Math.min(node.at, state.doc.length)).from;
  const text = state.sliceDoc(node.from, Math.min(node.to, node.from + FAR));
  const at = declarationOf(text, node.name)?.[0] ?? Math.max(0, text.indexOf(node.name));
  const from = state.doc.lineAt(node.from + at).from;
  headers.set(node, from);
  return from;
}

/** The first lines of what holds the line beginning at `pos`, outermost first, one of each. */
export function headersAt(state: EditorState, pos: number): number[] {
  const found: number[] = [];
  for (const node of outlinePath(currentStructure(state).outline, pos)) {
    const from = headerOf(state, node);
    if (from < pos && from > (found.at(-1) ?? -1)) found.push(from);
  }
  return found;
}

/** The text of the line at `from` with the colors it has, as far as they are known. */
function lineContent(view: EditorView, from: number): DocumentFragment {
  const line = view.state.doc.lineAt(from);
  const classes: string[][] = Array.from({ length: line.length }, () => []);
  for (const source of view.state.facet(EditorView.decorations)) {
    const set: DecorationSet = typeof source === "function" ? source(view) : source;
    set.between(line.from, line.to, (start, end, value) => {
      const name = (value.spec as { class?: string }).class;
      if (!name?.includes("cm-df-hl-") || start === end) return;
      for (let i = Math.max(start, line.from); i < Math.min(end, line.to); i += 1) classes[i - line.from]?.push(name);
    });
  }
  const content = document.createDocumentFragment();
  let begin = 0;
  for (let i = 1; i <= line.length; i += 1) {
    const now = classes[begin]?.join(" ") ?? "";
    if (i < line.length && (classes[i]?.join(" ") ?? "") === now) continue;
    const part = document.createElement("span");
    part.className = now;
    part.textContent = line.text.slice(begin, i);
    content.append(part);
    begin = i;
  }
  return content;
}

interface Measured {
  rows: number[];
  top: number;
  width: number;
  left: number;
  height: number;
  /** Whether the line of the cursor is under the rows. */
  covers: boolean;
}

class StickyLines implements PluginValue {
  readonly view: EditorView;
  readonly box = document.createElement("div");
  rows: number[] = [];
  height = 0;
  /** What was drawn, to leave it alone while nothing changes. */
  drawn = "";
  /** Whether the text was last scrolled to show the cursor, not by the user. */
  follows = false;

  constructor(view: EditorView) {
    this.view = view;
    this.box.className = "cm-df-sticky";
    this.box.hidden = true;
    view.dom.append(this.box);
    view.scrollDOM.addEventListener("scroll", this.look, { passive: true });
    for (const by of SCROLLED_BY) view.scrollDOM.addEventListener(by, this.leave, { passive: true });
    this.look();
  }

  readonly leave = () => {
    this.follows = false;
  };

  readonly look = () => {
    this.view.requestMeasure({ key: this, read: () => this.read(), write: (found) => this.write(found) });
  };

  update(update: ViewUpdate): void {
    const outline = currentStructure(update.startState).outline !== currentStructure(update.state).outline;
    if (update.docChanged || outline) this.drawn = "";
    if (update.transactions.some((transaction) => transaction.scrollIntoView)) this.follows = true;
    if (update.docChanged || outline || update.geometryChanged || update.viewportChanged) this.look();
  }

  read(): Measured {
    const { view } = this;
    const { scrollDOM, contentDOM, defaultLineHeight: height } = view;
    const box = scrollDOM.getBoundingClientRect();
    // How much of the text is above what is in sight.
    const above = box.top - view.documentTop;
    const rows: number[] = [];
    if (above > 0) {
      for (let i = 0; i < MOST; i += 1) {
        const block = view.lineBlockAtHeight(above + i * height);
        const from = headersAt(view.state, block.from)[i];
        if (from === undefined) break;
        rows.push(from);
      }
    }
    const cursor = rows.length > 0 && this.follows ? view.coordsAtPos(view.state.selection.main.head) : null;
    const under = box.top + rows.length * height;
    return {
      rows,
      covers: cursor !== null && cursor.bottom > box.top && cursor.top < under - 2,
      height,
      top: scrollDOM.offsetTop,
      width: scrollDOM.clientWidth,
      left: contentDOM.getBoundingClientRect().left - box.left + scrollDOM.scrollLeft,
    };
  }

  write({ rows, top, width, left, height, covers }: Measured): void {
    // Scrolling up to the cursor may lead into another method, whose line is one more.
    if (covers) queueMicrotask(this.uncover);
    this.rows = rows;
    this.height = height;
    const drawn = `${rows.join()} ${top} ${width} ${left} ${height}`;
    if (drawn === this.drawn) return;
    this.drawn = drawn;
    this.box.hidden = rows.length === 0;
    Object.assign(this.box.style, { top: `${top}px`, width: `${width}px` });
    this.box.replaceChildren(
      ...rows.map((from) => {
        const row = document.createElement("button");
        row.type = "button";
        row.tabIndex = -1;
        Object.assign(row.style, { height: `${height}px`, lineHeight: `${height}px`, paddingLeft: `${left + 6}px`, tabSize: `${this.view.state.tabSize}` });
        row.append(lineContent(this.view, from));
        row.addEventListener("mousedown", (event) => event.preventDefault());
        row.addEventListener("click", () => {
          this.view.dispatch({ selection: { anchor: from }, effects: EditorView.scrollIntoView(from, { y: "center" }) });
          this.view.focus();
        });
        return row;
      }),
    );
  }

  readonly uncover = () => {
    if (!this.follows || !this.box.isConnected) return;
    this.follows = false;
    this.view.dispatch({ effects: EditorView.scrollIntoView(this.view.state.selection.main.head) });
  };

  destroy(): void {
    for (const by of SCROLLED_BY) this.view.scrollDOM.removeEventListener(by, this.leave);
    this.view.scrollDOM.removeEventListener("scroll", this.look);
    this.box.remove();
  }
}

const plugin = ViewPlugin.fromClass(StickyLines, {
  // The cursor is not left under them.
  provide: (of) =>
    EditorView.scrollMargins.of((view) => {
      const shown = view.plugin(of);
      return shown && shown.rows.length > 0 ? { top: shown.rows.length * shown.height } : null;
    }),
});

const stickyTheme = EditorView.theme({
  ".cm-df-sticky": {
    position: "absolute",
    left: "0",
    zIndex: "5",
    overflow: "hidden",
    backgroundColor: "var(--df-surface)",
    borderBottom: "1px solid var(--df-border)",
    fontFamily: "var(--font-mono)",
  },
  ".cm-df-sticky button": {
    display: "block",
    width: "100%",
    padding: "0",
    border: "none",
    background: "none",
    color: "var(--df-fg)",
    font: "inherit",
    textAlign: "left",
    whiteSpace: "pre",
    overflow: "hidden",
    textOverflow: "ellipsis",
    cursor: "default",
  },
  ".cm-df-sticky button:hover": { backgroundColor: "var(--df-hover)" },
});

/** Keeps the first lines of what the text at the top belongs to in sight. */
export function stickyLines(): Extension {
  return [plugin, stickyTheme];
}
