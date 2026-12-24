import assert from "node:assert/strict";
import { test } from "node:test";

import { lineAt, rangeOf } from "../ui/links.js";

/**
 * A screen of `rows`; one starting with `>` goes on from the row before it.
 * @param {string[]} rows
 */
function screen(rows) {
  const lines = rows.map((row) => {
    const isWrapped = row.startsWith(">");
    const cells = [...(isWrapped ? row.slice(1) : row)].flatMap((char) =>
      char > "\u2e80" ? [{ char, width: 2 }, { char: "", width: 0 }] : [{ char: char === " " ? "" : char, width: 1 }],
    );
    return {
      isWrapped,
      length: cells.length,
      getCell: (/** @type {number} */ x) => ({ getChars: () => cells[x]?.char ?? "", getWidth: () => cells[x]?.width ?? 1 }),
    };
  });
  return /** @type {any} */ ({ getLine: (/** @type {number} */ y) => lines[y] });
}

test("a line over several rows is read whole from any of them", () => {
  const buffer = screen(["before", "see src/ma", ">in/a.txt  ", "after"]);
  for (const y of [2, 3]) {
    const { text, cells } = lineAt(buffer, y);
    assert.equal(text, "see src/main/a.txt");
    assert.deepEqual(rangeOf(cells, 4, 18), { start: { x: 5, y: 2 }, end: { x: 8, y: 3 } });
  }
  assert.equal(lineAt(buffer, 1).text, "before");
  assert.equal(lineAt(buffer, 9).text, "");
});

test("wide characters take two cells", () => {
  const { text, cells } = lineAt(screen(["在 说明.txt"]), 1);
  assert.equal(text, "在 说明.txt");
  assert.deepEqual(rangeOf(cells, 2, 8), { start: { x: 4, y: 1 }, end: { x: 11, y: 1 } });
  assert.deepEqual(rangeOf(cells, 2, 4), { start: { x: 4, y: 1 }, end: { x: 7, y: 1 } });
  assert.equal(rangeOf(cells, 2, 99), null);
});
