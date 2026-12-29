// Where the cells of a sheet stand, and what is found or taken from them.

import { lettersOf } from "./sheets.js";

export const ROW = 22;
const WIDTH = 88;

/** The left edge of each column and, last, the right edge of all; `least` columns are there. */
export function edges(sheet, least) {
  const lefts = [0];
  for (let n = 0; n < Math.max(sheet.columns, least); n += 1) lefts.push(lefts[n] + Math.min(sheet.widths.get(n) ?? WIDTH, 600));
  return lefts;
}

/** The last of `lefts` at or before `x`. */
export function columnAt(lefts, x) {
  let [low, high] = [0, lefts.length - 2];
  while (low < high) {
    const middle = Math.ceil((low + high) / 2);
    if (lefts[middle] <= x) low = middle;
    else high = middle - 1;
  }
  return Math.max(0, low);
}

/** The places `[sheet, row, column]` whose text or formula has `wanted` in it, in order. */
export function findCells(sheets, wanted) {
  const text = wanted.toLowerCase();
  const found = [];
  sheets.forEach((sheet, at) => {
    for (const [row, cells] of [...sheet.rows].sort(([a], [b]) => a - b)) {
      for (const [column, cell] of [...cells].sort(([a], [b]) => a - b)) {
        if (cell.text.toLowerCase().includes(text) || cell.formula?.toLowerCase().includes(text)) found.push([at, row, column]);
      }
    }
  });
  return found;
}

/** The corners of what is selected from `[row, column]` to another: top, left, bottom, right. */
export const boxOf = ([a, b], [c, d]) => [Math.min(a, c), Math.min(b, d), Math.max(a, c), Math.max(b, d)];

/** What is in the cells of `box`, a line for each row and tabs between columns. */
export function cellsText(sheet, [top, left, bottom, right]) {
  const lines = [];
  for (let row = top; row <= Math.min(bottom, sheet.count - 1); row += 1) {
    const line = [];
    for (let column = left; column <= Math.min(right, sheet.columns - 1); column += 1) line.push((sheet.rows.get(row)?.get(column)?.text ?? "").replace(/[\t\r\n]+/g, " "));
    lines.push(line.join("\t"));
  }
  return lines.join("\n");
}

/** `B2` or `B2:C9`. */
export function nameOf([top, left, bottom, right]) {
  const first = `${lettersOf(left)}${top + 1}`;
  return top === bottom && left === right ? first : `${first}:${lettersOf(right)}${bottom + 1}`;
}
