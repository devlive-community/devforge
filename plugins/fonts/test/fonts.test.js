import assert from "node:assert/strict";
import { test } from "node:test";
import { deflateSync } from "node:zlib";

import { characterAt, countOf, indexOf, numberOf, wanted } from "../ui/fonts/characters.js";
import { namesOf, rangesOf, readFont } from "../ui/fonts/sfnt.js";

const words = (...values) => values.flatMap((v) => [(v >> 8) & 255, v & 255]);
const long = (v) => [(v >>> 24) & 255, (v >>> 16) & 255, (v >>> 8) & 255, v & 255];
const tag = (text) => [...text].map((c) => c.charCodeAt(0));
const of = (...parts) => Uint8Array.from(parts.flat());

// A–C by a shift, x by the list of glyphs, y to none.
const four = of(words(0, 1, 3, 1), long(12), words(4, 44, 0, 6, 0, 0, 0), words(0x43, 0x79, 0xffff), words(0), words(0x41, 0x78, 0xffff), words(1 - 0x41, 0, 1), words(0, 4, 0), words(7, 0));
const twelve = of(words(0, 2, 3, 1), long(20), words(3, 10), long(20), words(12, 0), long(40), long(0), long(2), long(0x20), long(0x7e), long(1), long(0x1f600), long(0x1f601), long(96));

test("the characters are read from both kinds of table", () => {
  assert.deepEqual(rangesOf(four), [[0x41, 0x43], [0x78, 0x78]]);
  assert.deepEqual(rangesOf(twelve), [[0x20, 0x7e], [0x1f600, 0x1f601]]);
});

const text = (value) => [...value].flatMap((c) => words(c.charCodeAt(0)));
const names = of(words(0, 3, 42), words(1, 0, 0, 1, 3, 0), words(3, 1, 0x804, 1, 4, 3), words(3, 1, 0x409, 1, 4, 7), tag("Mac"), text("中文"), text("En"));

test("names are in English where there are several", () => {
  assert.equal(namesOf(names).get(1), "En");
});

function sfnt(tables) {
  let at = 12 + tables.length * 16;
  const entries = tables.flatMap(([name, bytes]) => {
    const entry = [...tag(name), ...long(0), ...long(at), ...long(bytes.length)];
    at += bytes.length;
    return entry;
  });
  return of(long(0x10000), words(tables.length, 0, 0, 0), entries, ...tables.map(([, bytes]) => [...bytes]));
}

const axes = of(words(1, 0, 16, 2, 2, 20, 0, 0), tag("wght"), long(100 << 16), long(400 << 16), long(900 << 16), words(0, 1), tag("none"), long(5 << 16), long(5 << 16), long(5 << 16), words(0, 1));

test("a font tells its names, characters and axes", async () => {
  const font = await readFont(sfnt([["cmap", four], ["name", names], ["fvar", axes], ["maxp", of(long(0x10000), words(5))]]));
  assert.equal(font.format, "TrueType");
  assert.equal(font.glyphs, 5);
  assert.deepEqual(font.axes, [{ tag: "wght", name: "En", min: 100, value: 400, max: 900 }]);
  assert.equal(countOf(font.ranges), 4);
});

test("a WOFF font is unpacked, and what is no font is told", async () => {
  const packed = deflateSync(twelve);
  const woff = of(tag("wOFF"), long(0x10000), long(0), words(1, 0), new Array(28).fill(0), tag("cmap"), long(64), long(packed.length), long(twelve.length), long(0), [...packed]);
  const font = await readFont(woff);
  assert.equal(font.format, "WOFF");
  assert.equal(countOf(font.ranges), 97);
  assert.equal((await readFont(of(tag("wOF2"), new Array(20).fill(0)))).ranges, null);
  assert.equal(await readFont(of(tag("no font at all"))), null);
  assert.equal(await readFont(of([1])), null);
});

test("a character is found by itself and by its number", () => {
  const ranges = [[0x41, 0x43], [0x4e00, 0x4e01]];
  assert.equal(characterAt(ranges, 3), 0x4e00);
  assert.equal(characterAt(ranges, 5), undefined);
  assert.equal(indexOf(ranges, 0x4e01), 4);
  assert.equal(indexOf(ranges, 0x44), -1);
  assert.deepEqual(["中", "U+4e2d", "\\u4E2D", "&#x4e2d;", "4e2d", "", "nothing", "ffffff"].map(wanted), [0x4e2d, 0x4e2d, 0x4e2d, 0x4e2d, 0x4e2d, undefined, undefined, undefined]);
  assert.equal(numberOf(0x41), "U+0041");
});
