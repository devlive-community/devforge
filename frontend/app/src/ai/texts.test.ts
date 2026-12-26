import assert from "node:assert/strict";
import { test } from "node:test";

import { MOST_BYTES, itemsOf, textOf } from "./texts.ts";

const file = (name: string, parts: BlobPart[]) => Object.assign(new Blob(parts), { name });

test("text files are read, others and large ones are not", async () => {
  assert.deepEqual(await textOf(file("说明.md", ["你好\n"])), { name: "说明.md", text: "你好\n" });
  assert.equal(await textOf(file("a.bin", [new Uint8Array([0xff, 0xfe, 1])])), null);
  assert.equal(await textOf(file("b.bin", ["a\0b"])), null);
  assert.equal(await textOf(file("big.log", ["x".repeat(MOST_BYTES + 1)])), null);
  assert.deepEqual(itemsOf([{ name: "a", text: "b" }]), [{ kind: "attachment", title: "a", text: "b", priority: "mentioned" }]);
});
