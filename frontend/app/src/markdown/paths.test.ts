import assert from "node:assert/strict";
import { test } from "node:test";

import { isMarkdown, pathFrom, pictureMarkdown } from "./paths.ts";

test("addresses lead from the document's folder, or the project's", () => {
  const from = (address: string) => pathFrom("/w/shop/docs/guide.md", "/w/shop", address);
  assert.equal(from("img/a%20b.png?raw=true"), "/w/shop/docs/img/a b.png");
  assert.equal(from("../README.md#start"), "/w/shop/README.md");
  assert.equal(from("/LICENSE"), "/w/shop/LICENSE");
  assert.equal(from("100%.md"), "/w/shop/docs/100%.md");
  for (const other of ["https://example.com/a.png", "//example.com/a.png", "\\\\server\\a.png", "#top", "mailto:a@example.com", ""]) {
    assert.equal(from(other), null, other);
  }
  assert.equal(pathFrom("C:\\w\\docs\\a.md", "C:\\w", "../b.png"), "C:/w/b.png");
  assert.ok(isMarkdown("/w/README.MD") && !isMarkdown("/w/cmd"));
});

test("a picture is written so that its address holds", () => {
  assert.deepEqual(pictureMarkdown("images/My Cat (1).png", ""), { text: "![](images/My%20Cat%20%281%29.png)", cursor: 2 });
  assert.deepEqual(pictureMarkdown("images/a.png", "A [x]"), { text: "![A  x](images/a.png)", cursor: 21 });
});
