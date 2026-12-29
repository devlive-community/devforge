import assert from "node:assert/strict";
import { test } from "node:test";

import { density, pageAt, placed, stepped } from "../ui/pdf/pages.js";
import { clean, find, lettersOf, pageText } from "../ui/pdf/text.js";

const items = [
  { type: "beginMarkedContent" },
  { str: "第⼀⻚：订单", hasEOL: true },
  { str: "服务 The of", hasEOL: false },
  { str: "ﬁce ", hasEOL: true },
  { str: "", hasEOL: true },
  { str: "", hasEOL: true },
  { str: "End", hasEOL: false },
];

test("a page's text has the letters it means, line by line", () => {
  assert.equal(clean("⻓⻋，：ﬂ"), "长车，：fl");
  assert.equal(pageText(items), "第一页：订单\n服务 The office\n\nEnd");
});

test("what is searched is found over the end of a line, whatever its case", () => {
  const page = lettersOf(items);
  assert.deepEqual(find(page, "订单服务"), [{ from: [0, 4], to: [1, 1] }]);
  assert.deepEqual(find(page, "OFFICE"), [{ from: [1, 7], to: [2, 2] }]);
  assert.deepEqual(find(page, "第一页").length, 1);
  assert.deepEqual(find(page, "  "), []);
  assert.deepEqual(find(page, "none"), []);
});

test("pages are found by their place, and zoomed in steps", () => {
  const { tops, height } = placed([[10, 100], [10, 50], [10, 100]], 2);
  assert.deepEqual(tops, [12, 224, 336]);
  assert.equal(height, 548);
  assert.deepEqual([0, 223, 224, 9999].map((y) => pageAt(tops, y)), [0, 0, 1, 2]);
  assert.equal(stepped(1, true), 1.1);
  assert.equal(stepped(0.93, false), 0.9);
  assert.equal(stepped(4, true), 4);
  assert.equal(density(800, 1000, 2), 2);
  assert.ok(density(8000, 10000, 2) < 0.5);
});
