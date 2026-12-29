// The selected lines with the colors they have in the editor, and a picture of them.

import type { EditorView } from "@codemirror/view";

import { type Look, Looks, coloredIn } from "./textColors.ts";

/** The most lines a picture shows, and how many columns wide it may get before lines wrap. */
export const MOST_PICTURED = 200;
const COLUMNS = 120;
const SIZE = 14;
const LINE = 21;
/** The space around the code, and around its card when that is shown on a background. */
const INSIDE = 20;
const OUTSIDE = 32;
const HEADING = 36;
/** Browsers draw nothing on a canvas that is higher. */
const HIGHEST = 16_000;

export interface PicturedLine {
  number: number;
  parts: { text: string; look: Look }[];
}

/** The code to draw, with the colors and the font of the editor it is from. */
export interface PicturedCode {
  lines: PicturedLine[];
  /** How many of the chosen lines are not in it, as there are too many. */
  left: number;
  font: string;
  background: string;
  around: string;
  muted: string;
  border: string;
  plain: string;
}

export interface PictureOptions {
  /** Above the code; none when empty. */
  title: string;
  numbers: boolean;
  /** Whether the code is a card on a colored background. */
  framed: boolean;
}

/** How many columns all of `lines` that have text begin with in white space. */
export function commonIndent(lines: readonly string[]): number {
  const indents = lines.filter((line) => line.trim() !== "").map((line) => line.length - line.trimStart().length);
  return indents.length > 0 ? Math.min(...indents) : 0;
}

/** `text` with its tabs as spaces, the first character being at `column`. */
export function untabbed(text: string, column: number, tab: number): string {
  let shown = "";
  for (const letter of text) shown += letter === "\t" ? " ".repeat(tab - ((column + shown.length) % tab)) : letter;
  return shown;
}

/** Cuts the parts of a line into rows of at most `columns` characters. */
export function wrapped<T extends { text: string }>(parts: readonly T[], columns: number): T[][] {
  const rows: T[][] = [[]];
  let room = columns;
  for (const part of parts) {
    let rest = [...part.text];
    while (rest.length > 0) {
      if (room === 0) {
        rows.push([]);
        room = columns;
      }
      rows.at(-1)!.push({ ...part, text: rest.slice(0, room).join("") });
      const taken = Math.min(room, rest.length);
      rest = rest.slice(taken);
      room -= taken;
    }
  }
  return rows;
}

/** The selected lines of `view`, or all when nothing is selected, without what all are indented by. */
export function picturedCode(view: EditorView): PicturedCode {
  const { state } = view;
  const { doc } = state;
  const { from, to, empty } = state.selection.main;
  const first = empty ? 1 : doc.lineAt(from).number;
  let last = empty ? doc.lines : doc.lineAt(to).number;
  // A selection that ends before the first character of a line does not mean that line.
  if (!empty && last > first && doc.line(last).from === to) last -= 1;
  while (last > first && doc.line(last).text.trim() === "") last -= 1;
  const shown = Math.min(last, first + MOST_PICTURED - 1);
  const style = getComputedStyle(view.dom);
  const looks = new Looks(view);
  const plain = looks.of("");
  const colors = coloredIn(view, doc.line(first).from, doc.line(shown).to, true);
  const texts = Array.from({ length: shown - first + 1 }, (_, i) => untabbed(doc.line(first + i).text, 0, state.tabSize));
  const indent = commonIndent(texts);
  const lines = texts.map((_, i) => {
    const line = doc.line(first + i);
    const parts: PicturedLine["parts"] = [];
    let column = 0;
    const add = (start: number, end: number, look: Look) => {
      if (start >= end) return;
      const text = untabbed(line.text.slice(start, end), column, state.tabSize);
      const hidden = Math.max(0, indent - column);
      column += text.length;
      if (text.length > hidden) parts.push({ text: text.slice(hidden), look });
    };
    let at = 0;
    for (const color of colors) {
      if (color.to <= line.from) continue;
      if (color.from >= line.to) break;
      const start = Math.max(0, color.from - line.from);
      const end = Math.min(line.length, color.to - line.from);
      add(at, start, plain);
      add(start, end, looks.of(color.classes));
      at = end;
    }
    add(at, line.length, plain);
    return { number: first + i, parts };
  });
  const color = (name: string) => style.getPropertyValue(name).trim();
  return {
    lines,
    left: last - shown,
    font: getComputedStyle(view.contentDOM).fontFamily,
    background: color("--df-surface"),
    around: color("--df-primary-soft") || color("--df-bg"),
    muted: color("--df-fg-subtle"),
    border: color("--df-border"),
    plain: plain.color,
  };
}

/** Draws `code` on `canvas`, twice as large as it is shown, for sharp letters elsewhere. */
export function drawCode(canvas: HTMLCanvasElement, code: PicturedCode, options: PictureOptions): void {
  const pen = canvas.getContext("2d");
  if (!pen) return;
  const font = (look?: Look) => `${look?.italic ? "italic " : ""}${SIZE}px ${code.font}`;
  pen.font = font();
  const rows = code.lines.flatMap(({ number, parts }) => wrapped(parts, COLUMNS).map((row, i) => ({ number: i === 0 ? String(number) : "", row })));
  const letter = pen.measureText("0").width;
  const gutter = options.numbers ? Math.ceil(letter * (String(code.lines.at(-1)?.number ?? 1).length + 2)) : 0;
  const widths = rows.map(({ row }) =>
    row.reduce((sum, { text, look }) => {
      pen.font = font(look);
      return sum + pen.measureText(text).width;
    }, 0),
  );
  pen.font = font();
  const title = options.title ? pen.measureText(options.title).width : 0;
  const outside = options.framed ? OUTSIDE : 0;
  const heading = options.title ? HEADING : 0;
  const cardWidth = Math.ceil(Math.max(240, gutter + Math.max(0, ...widths), title) + 2 * INSIDE);
  const cardHeight = heading + rows.length * LINE + 2 * INSIDE;
  const [width, height] = [cardWidth + 2 * outside, cardHeight + 2 * outside];
  const scale = Math.min(2, HIGHEST / height);
  canvas.width = Math.round(width * scale);
  canvas.height = Math.round(height * scale);
  pen.scale(scale, scale);
  if (options.framed) {
    pen.fillStyle = code.background;
    pen.fillRect(0, 0, width, height);
    pen.fillStyle = code.around;
    pen.fillRect(0, 0, width, height);
  }
  pen.fillStyle = code.background;
  pen.beginPath();
  pen.roundRect(outside, outside, cardWidth, cardHeight, options.framed ? 10 : 0);
  pen.fill();
  if (options.framed) {
    pen.strokeStyle = code.border;
    pen.stroke();
  }
  pen.textBaseline = "middle";
  if (options.title) {
    pen.font = font();
    pen.fillStyle = code.muted;
    pen.fillText(options.title, outside + INSIDE, outside + INSIDE / 2 + HEADING / 2);
  }
  rows.forEach(({ number, row }, i) => {
    const y = outside + heading + INSIDE + i * LINE + LINE / 2;
    let x = outside + INSIDE;
    if (options.numbers) {
      pen.font = font();
      pen.fillStyle = code.muted;
      pen.fillText(number, x + gutter - letter * 2 - pen.measureText(number).width, y);
      x += gutter;
    }
    for (const { text, look } of row) {
      pen.font = font(look);
      pen.fillStyle = look.color;
      pen.globalAlpha = look.opacity;
      pen.fillText(text, x, y);
      const end = x + pen.measureText(text).width;
      if (look.struck) pen.fillRect(x, y, end - x, 1);
      pen.globalAlpha = 1;
      x = end;
    }
  });
}
