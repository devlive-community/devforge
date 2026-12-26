import assert from "node:assert/strict";
import { test } from "node:test";

import * as b from "../ui/hex/bytes.js";

const of = (...bytes) => Uint8Array.from(bytes);

test("offsets are read as hexadecimal and decimal numbers", () => {
  assert.deepEqual(["0x1F", " 1fh ", "31", "0x1_0000", "zz", "", "-1", "0x"].map(b.parseOffset), [31, 31, 31, 65536, null, null, null, null]);
  assert.equal(b.offsetText(31, 100), "0000001F");
  assert.equal(b.offsetText(0, 2 ** 40), "0000000000");
});

test("what is looked for is pairs of digits or a text", () => {
  assert.deepEqual([...b.pattern("CA fe,0xBA", true)], [0xca, 0xfe, 0xba]);
  assert.equal(b.pattern("abc", true), null);
  assert.equal(b.pattern("xy", true), null);
  assert.deepEqual([...b.pattern("é", false)], [0xc3, 0xa9]);
  assert.equal(b.pattern("", false), null);
});

test("bytes are found where they are, half matches skipped", () => {
  assert.equal(b.indexOf(of(1, 1, 2, 1, 2, 3), of(1, 2, 3)), 3);
  assert.equal(b.indexOf(of(1, 2), of(1, 2, 3)), -1);
  assert.equal(b.lastIndexOf(of(1, 2, 1, 2, 1), of(1, 2)), 2);
  assert.equal(b.lastIndexOf(of(2, 2), of(1)), -1);
});

test("the search crosses the parts it reads, goes round and can be ended", async () => {
  const size = 1_200_000;
  const data = new Uint8Array(size);
  const edge = 512 * 1024;
  data.set([7, 8, 9], edge);
  data.set([7, 8, 9], 10);
  const run = (from, back, step = () => true) =>
    b.search({ size, wanted: of(7, 8, 9), from, back, step, read: async (at, length) => data.subarray(at, at + length) });
  assert.equal(await run(0, false), 10);
  assert.equal(await run(10, false), edge);
  assert.equal(await run(edge, false), 10);
  assert.equal(await run(edge, true), 10);
  assert.equal(await run(10, true), edge);
  assert.equal(await run(edge, false, () => false), null);
  data.fill(0);
  assert.equal(await run(5, false), -1);
  // The only one there is, with the cursor on it.
  data.set([7, 8, 9], size - 3);
  assert.equal(await run(size - 3, false), size - 3);
  assert.equal(await run(size - 3, true), size - 3);
});

test("values are read in both byte orders, and only when there are enough bytes", () => {
  const read = (bytes, little) => Object.fromEntries(b.values(bytes, little));
  assert.equal(read(of(0xff, 0xfe), true).int16, "-257");
  assert.equal(read(of(0xff, 0xfe), false).uint16, "65534");
  assert.equal(read(of(0xff, 0xfe), true).int32, "—");
  assert.equal(read(of(0, 0, 0x80, 0x3f), true).float32, "1");
  assert.equal(read(of(255, 255, 255, 255, 255, 255, 255, 255), true).uint64, "18446744073709551615");
  assert.equal(b.character(of(0xe4, 0xb8, 0xad)), "中 U+4E2D");
  assert.equal(b.character(of(0x0a)), "U+000A");
  assert.equal(b.character(of(0xe4, 0xb8)), "—");
});

test("the scroll bar reaches the first and the last row of any file", () => {
  for (const rows of [1, 10, 1000, 50_000_000]) {
    const at = b.scale(rows, 20, 400);
    assert.equal(at.rowAt(0), 0);
    assert.equal(at.rowAt(at.height), at.most);
    assert.equal(at.rowAt(at.topOf(at.most)), at.most);
  }
  assert.ok(b.scale(50_000_000, 20, 400).scaled);
});
