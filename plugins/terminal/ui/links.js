// The lines of a terminal's screen as text, to find links in: a line longer than the terminal
// is wide goes on over several rows, and wide characters take two cells.

/** @typedef {import("./vendor/xterm.mjs").IBuffer} Buffer */

/** The most rows of one line that are read. */
const MOST_ROWS = 50;

/**
 * The whole line that the row `y` (from 1) is part of, with the cell each UTF-16 unit stands in
 * (`x` and `y` from 1).
 * @param {Buffer} buffer @param {number} y
 * @returns {{ text: string, cells: { x: number, y: number, width: number }[] }}
 */
export function lineAt(buffer, y) {
  let first = y - 1;
  while (first > 0 && y - first < MOST_ROWS && buffer.getLine(first)?.isWrapped) first--;
  let text = "";
  const cells = [];
  for (let row = first; row < first + MOST_ROWS; row++) {
    const line = buffer.getLine(row);
    if (!line || (row > first && !line.isWrapped)) break;
    for (let x = 0; x < line.length; x++) {
      const cell = line.getCell(x);
      const width = cell?.getWidth() ?? 1;
      // The second half of a wide character.
      if (width === 0) continue;
      const chars = cell?.getChars() || " ";
      for (let i = 0; i < chars.length; i++) cells.push({ x: x + 1, y: row + 1, width });
      text += chars;
    }
  }
  return { text: text.trimEnd(), cells };
}

/**
 * Where `[start, end)` of the line stands on the screen, both ends included.
 * @param {{ x: number, y: number, width: number }[]} cells @param {number} start @param {number} end
 */
export function rangeOf(cells, start, end) {
  const [from, to] = [cells[start], cells[end - 1]];
  return from && to ? { start: { x: from.x, y: from.y }, end: { x: to.x + to.width - 1, y: to.y } } : null;
}
