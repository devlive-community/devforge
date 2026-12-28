import assert from "node:assert/strict";
import { test } from "node:test";

import { colorPlaces, colorsIn, formatColor, parseColor, writeColor } from "./colors.ts";

const texts = (line: string, places: "style" | "markup" | "code") => colorsIn(line, places).map((found) => found.text);

test("colors are read in every form", () => {
  const orange = { r: 255, g: 136, b: 0, a: 1 };
  for (const text of ["#f80", "#FF8800", "rgb(255, 136, 0)", "rgb(255 136 0)", "rgba(255,136,0,1)", "hsl(32, 100%, 50%)", "hsl(32deg 100% 50% / 100%)", "0xFFff8800"])
    assert.deepEqual(parseColor(text), orange, text);
  assert.equal(parseColor("#ff880080")?.a, 128 / 255);
  assert.equal(parseColor("rgb(100% 0% 0% / 50%)")?.a, 0.5);
  assert.deepEqual(parseColor("RebeccaPurple"), { r: 102, g: 51, b: 153, a: 1 });
  for (const text of ["#ff88f", "rgb(var(--x))", "rgb(1, 2)", "hsl(from red h s l)", "nocolor", "0xFF8800", ""]) assert.equal(parseColor(text), null, text);
});

test("a color is written as the one it replaces", () => {
  const color = { r: 18, g: 171, b: 52, a: 1 };
  assert.equal(writeColor(color, "#fff"), "#12ab34");
  assert.equal(writeColor(color, "#FFF"), "#12AB34");
  assert.equal(writeColor(color, "red"), "#12ab34");
  assert.equal(writeColor(color, "rgba(1, 2, 3, 0.5)"), "rgb(18, 171, 52)");
  assert.equal(writeColor({ ...color, a: 0.5 }, "rgb(1 2 3)"), "rgb(18 171 52 / 0.5)");
  assert.equal(writeColor({ ...color, a: 0.5 }, "#fff"), "#12ab3480");
  assert.equal(writeColor(color, "0xFF000000"), "0xFF12AB34");
  assert.equal(writeColor(color, "hsl(1 2% 3%)"), "hsl(133 81% 37%)");
  for (const form of ["hex", "rgb"] as const) assert.deepEqual(parseColor(formatColor(color, form)), color);
});

test("in a style sheet colors are values, not selectors", () => {
  assert.deepEqual(texts("  border: 1px solid #ddd; color: red", "style"), ["#ddd", "red"]);
  assert.deepEqual(texts("$main: #0af;", "style"), ["#0af"]);
  assert.deepEqual(texts("a { color: #fff } #add { background: rgba(0, 0, 0, .5) }", "style"), ["#fff", "rgba(0, 0, 0, .5)"]);
  assert.deepEqual(texts("a:hover #add {", "style"), []);
  assert.deepEqual(texts("#add, .red {", "style"), []);
  assert.deepEqual(texts("  background: var(--red) url(red.png) no-repeat;", "style"), []);
  assert.deepEqual(texts("  rgb(1, 2, 3),", "style"), ["rgb(1, 2, 3)"]);
});

test("elsewhere they are whole strings", () => {
  assert.deepEqual(texts('const a = "#ff8800", b = "see #123456", c = `hsl(1, 2%, 3%)`;', "code"), ["#ff8800", "hsl(1, 2%, 3%)"]);
  assert.deepEqual(texts("val Accent = Color(0xFF12AB34)", "code"), ["0xFF12AB34"]);
  assert.deepEqual(texts("# 0xFF12AB34 #abcdef", "code"), []);
  assert.deepEqual(texts('class="text-[#12ab34] red"', "code"), ["#12ab34"]);
  assert.deepEqual(texts('<p style="color: #fff; margin: 0" fill="#000">Fixed: #123</p>', "markup"), ["#fff", "#000"]);
});

test("files that are read have none", () => {
  assert.equal(colorPlaces("/a/b.scss"), "style");
  assert.equal(colorPlaces("/a/App.vue"), "markup");
  assert.equal(colorPlaces("C:\\a\\Theme.kt"), "code");
  assert.equal(colorPlaces("/a.b/README"), null);
  assert.equal(colorPlaces("/a/notes.md"), null);
});
