import assert from "node:assert/strict";
import { test } from "node:test";

import { PLAIN, parse } from "./ansi.ts";

test("plain text is one piece", () => {
  assert.deepEqual(parse("hello\nworld").pieces, [{ text: "hello\nworld", style: PLAIN }]);
});

test("colors and styles split the text", () => {
  const { pieces, style } = parse("a\x1b[1;31mb\x1b[0mc\x1b[92m");
  assert.deepEqual(
    pieces.map((p) => [p.text, p.style.fg, p.style.bold]),
    [
      ["a", null, false],
      ["b", 1, true],
      ["c", null, false],
    ],
  );
  assert.equal(style.fg, 10, "the style carries on to the next chunk");
  assert.equal(parse("d", style).pieces[0]?.style.fg, 10);
});

test("256 and true colors become hex", () => {
  assert.equal(parse("\x1b[38;5;196mx").pieces[0]?.style.fg, "#ff0000");
  assert.equal(parse("\x1b[38;5;244mx").pieces[0]?.style.fg, "#808080");
  assert.equal(parse("\x1b[48;2;1;2;255mx").pieces[0]?.style.bg, "#0102ff");
});

test("other sequences are dropped", () => {
  assert.equal(
    parse("a\x1b[2Kb\x1b]0;title\x07c\x1b[?25ld")
      .pieces.map((p) => p.text)
      .join(""),
    "abcd",
  );
  assert.equal(parse("10%\r50%\r100%\n").pieces[0]?.text, "100%\n");
});
