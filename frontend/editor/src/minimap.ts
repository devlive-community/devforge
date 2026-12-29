// A small picture of the text right of it: the shape of the file, in its colors, with the part
// in sight marked. A click goes there; dragging scrolls.

import type { Extension } from "@codemirror/state";
import { EditorView, type PluginValue, ViewPlugin, type ViewUpdate } from "@codemirror/view";

import { Looks, coloredIn } from "./textColors.ts";

export const MAP_WIDTH = 84;
/** The height of a line, of which the last pixel is empty, and the width of a character. */
const LINE = 3;
const LETTER = 0.8;
const COLUMNS = Math.floor((MAP_WIDTH - 4) / LETTER);
/** In a narrower editor the text needs the room. */
const NARROW = 420;

/** Where the map is while the text is scrolled: how far the map itself is, and the mark of what
 * is in sight. `first` and `last` are the lines in sight, from 0; `share` how far the text is
 * scrolled, from 0 to 1. */
export function placedMap(lines: number, height: number, first: number, last: number, share: number): { scroll: number; top: number; size: number } {
  const scroll = Math.max(0, lines * LINE - height) * Math.max(0, Math.min(1, share));
  return { scroll, top: first * LINE - scroll, size: Math.max(LINE * 2, (last - first + 1) * LINE) };
}

/** The column each character of `text` begins at, and the one after the last; `tab` says how wide
 * tabs are. What is right of the map is left out. */
export function columnsOf(text: string, tab: number): number[] {
  const columns: number[] = [];
  let column = 0;
  for (let i = 0; i < text.length && column < COLUMNS; i += 1) {
    columns.push(column);
    column += text[i] === "\t" ? tab - (column % tab) : 1;
  }
  columns.push(column);
  return columns;
}

interface Measured {
  /** The text needs the room, or the editor is hidden. */
  off: boolean;
  top: number;
  height: number;
  scroll: number;
  mark: number;
  size: number;
}

class Minimap implements PluginValue {
  readonly view: EditorView;
  readonly beside: number;
  readonly box = document.createElement("div");
  readonly canvas = document.createElement("canvas");
  readonly mark = document.createElement("div");
  readonly looks: Looks;
  /** What was drawn, to leave it alone while only the mark moves. */
  drawn = "";
  scroll = 0;
  /** While the mark is dragged: from where, and how far the text was. */
  dragged: { y: number; top: number } | null = null;

  constructor(view: EditorView, beside: number) {
    this.view = view;
    this.beside = beside;
    this.looks = new Looks(view);
    this.box.className = "cm-df-minimap";
    this.box.setAttribute("aria-hidden", "true");
    this.box.style.right = `${beside}px`;
    this.mark.className = "cm-df-minimap-mark";
    this.box.append(this.canvas, this.mark);
    this.box.addEventListener("pointerdown", this.press);
    this.box.addEventListener("pointermove", this.drag);
    this.box.addEventListener("pointerup", this.release);
    this.box.addEventListener("pointercancel", this.release);
    this.box.addEventListener("wheel", this.wheel, { passive: true });
    view.dom.append(this.box);
    view.scrollDOM.addEventListener("scroll", this.look, { passive: true });
    this.look();
  }

  update(update: ViewUpdate): void {
    // New colors come as transactions without a change of the text.
    if (update.docChanged || update.transactions.some((transaction) => transaction.effects.length > 0)) this.drawn = "";
    if (this.drawn === "" || update.geometryChanged || update.viewportChanged) this.look();
  }

  readonly look = () => {
    this.view.requestMeasure({ key: this, read: () => this.read(), write: (found) => this.write(found) });
  };

  read(): Measured {
    const { view } = this;
    const { scrollDOM, dom } = view;
    const height = scrollDOM.clientHeight;
    const off = height === 0 || dom.clientWidth < NARROW;
    const above = view.documentPadding.top;
    const lineAt = (y: number) => view.state.doc.lineAt(view.lineBlockAtHeight(Math.max(0, y - above)).from).number - 1;
    const most = scrollDOM.scrollHeight - height;
    const { scroll, top, size } = placedMap(view.state.doc.lines, height, lineAt(scrollDOM.scrollTop), lineAt(scrollDOM.scrollTop + height - 1), most > 0 ? scrollDOM.scrollTop / most : 0);
    return { off, top: scrollDOM.offsetTop, height, scroll, mark: top, size };
  }

  write({ off, top, height, scroll, mark, size }: Measured): void {
    this.box.hidden = off;
    this.view.scrollDOM.style.marginRight = off ? "" : `${this.beside + MAP_WIDTH}px`;
    if (off) return;
    this.scroll = scroll;
    Object.assign(this.box.style, { top: `${top}px`, height: `${height}px` });
    Object.assign(this.mark.style, { top: `${mark}px`, height: `${size}px` });
    if (this.looks.changed()) this.drawn = "";
    const wanted = `${Math.round(scroll)} ${height}`;
    if (wanted === this.drawn) return;
    this.drawn = wanted;
    this.draw(Math.round(scroll), height);
  }

  draw(scroll: number, height: number): void {
    const { state } = this.view;
    const ratio = window.devicePixelRatio || 1;
    this.canvas.width = Math.round(MAP_WIDTH * ratio);
    this.canvas.height = Math.round(height * ratio);
    Object.assign(this.canvas.style, { width: `${MAP_WIDTH}px`, height: `${height}px` });
    const pen = this.canvas.getContext("2d");
    if (!pen) return;
    pen.scale(ratio, ratio);
    const plain = this.looks.of("").color;
    const first = Math.floor(scroll / LINE) + 1;
    const last = Math.min(state.doc.lines, Math.ceil((scroll + height) / LINE) + 1);
    if (first > last) return;
    const colors = coloredIn(this.view, state.doc.line(first).from, state.doc.line(last).to);
    let next = 0;
    for (let number = first; number <= last; number += 1) {
      const line = state.doc.line(number);
      const text = line.text.slice(0, COLUMNS);
      if (text.trim() === "") continue;
      const columns = columnsOf(text, state.tabSize);
      const y = (number - 1) * LINE - scroll;
      const run = (from: number, to: number, color: string) => {
        pen.fillStyle = color;
        for (const word of text.slice(from, to).matchAll(/\S+/g)) {
          const [start, end] = [columns[from + word.index], columns[from + word.index + word[0].length]];
          if (start !== undefined && end !== undefined) pen.fillRect(2 + start * LETTER, y, (end - start) * LETTER, LINE - 1);
        }
      };
      let at = 0;
      while (next < colors.length && colors[next]!.to <= line.from) next += 1;
      // A color may go on in the next line, so the last one is looked at again there.
      for (let i = next; i < colors.length && colors[i]!.from < line.from + text.length; i += 1) {
        const { from, to, classes } = colors[i]!;
        const start = Math.max(0, from - line.from);
        run(at, start, plain);
        at = Math.min(text.length, to - line.from);
        run(start, at, this.looks.of(classes).color);
      }
      run(at, text.length, plain);
    }
  }

  readonly press = (event: PointerEvent) => {
    if (event.button !== 0) return;
    event.preventDefault();
    const { view } = this;
    const y = event.clientY - this.box.getBoundingClientRect().top;
    const { offsetTop: top, offsetHeight: size } = this.mark;
    if (y < top || y > top + size) {
      const line = Math.max(1, Math.min(view.state.doc.lines, Math.floor((y + this.scroll) / LINE) + 1));
      const block = view.lineBlockAt(view.state.doc.line(line).from);
      view.scrollDOM.scrollTop = block.top + view.documentPadding.top - (view.scrollDOM.clientHeight - block.height) / 2;
    }
    this.dragged = { y: event.clientY, top: view.scrollDOM.scrollTop };
    this.box.setPointerCapture(event.pointerId);
    view.focus();
  };

  readonly drag = (event: PointerEvent) => {
    if (!this.dragged) return;
    const { scrollDOM, state } = this.view;
    const height = scrollDOM.clientHeight;
    // As far as the mark can move, the text can be scrolled.
    const room = Math.min(state.doc.lines * LINE, height) - this.mark.offsetHeight;
    if (room > 0) scrollDOM.scrollTop = this.dragged.top + ((event.clientY - this.dragged.y) / room) * (scrollDOM.scrollHeight - height);
  };

  readonly release = () => {
    this.dragged = null;
  };

  readonly wheel = (event: WheelEvent) => {
    this.view.scrollDOM.scrollTop += event.deltaMode === WheelEvent.DOM_DELTA_LINE ? event.deltaY * this.view.defaultLineHeight : event.deltaY;
  };

  destroy(): void {
    this.view.scrollDOM.removeEventListener("scroll", this.look);
    this.view.scrollDOM.style.marginRight = "";
    this.box.remove();
  }
}

const minimapTheme = EditorView.theme({
  ".cm-df-minimap": { position: "absolute", width: `${MAP_WIDTH}px`, overflow: "hidden", cursor: "default", touchAction: "none", borderLeft: "1px solid var(--df-border)" },
  ".cm-df-minimap[hidden]": { display: "none" },
  ".cm-df-minimap canvas": { display: "block", opacity: "0.65" },
  ".cm-df-minimap-mark": { position: "absolute", left: "0", right: "0", backgroundColor: "color-mix(in srgb, var(--df-fg) 10%, transparent)" },
  ".cm-df-minimap:hover .cm-df-minimap-mark": { backgroundColor: "color-mix(in srgb, var(--df-fg) 16%, transparent)" },
});

/** Shows a map of the text right of it, `beside` pixels from the edge. */
export function minimap(beside: number): Extension {
  return [ViewPlugin.define((view) => new Minimap(view, beside)), minimapTheme];
}
