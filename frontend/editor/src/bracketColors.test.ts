import assert from "node:assert/strict";
import { test } from "node:test";

import { bracketsOf } from "./bracketColors.ts";

const JAVA = { line: "//", block: { open: "/*", close: "*/" } };
/** Each bracket with a partner, followed by how deep it is. */
const depths = (text: string) => {
  const { at, depth } = bracketsOf(text, JAVA);
  return at.map((place, i) => `${text[place]}${depth[i]}`).join(" ");
};

test("both of a pair are as deep", () => {
  assert.equal(depths("a(b[c], {d})"), "(0 [1 ]1 {1 }1 )0");
});

test("those in strings and comments are passed over", () => {
  assert.equal(depths('a("(", \'[\') // {\n/* ( */ {}'), "(0 )0 {0 }0");
  assert.equal(depths('f("""\n(\n""")'), "(0 )0");
});

test("a quote that does not end on its line is no string", () => {
  assert.equal(depths("fn a<'x, 'y>(b: &'x c) {\n}"), "(0 )0 {0 }0");
  assert.equal(depths("it's (a)\n(b)"), "(0 )0 (0 )0");
});

test("one without a partner stays plain and does not move the others", () => {
  assert.equal(depths(") (a] )"), "(0 )0");
  assert.equal(depths("{ ( }"), "{0 }0");
});
