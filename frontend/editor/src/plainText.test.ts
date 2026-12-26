import assert from "node:assert/strict";
import { test } from "node:test";

import { PlainText } from "./plainText.ts";
import type { Change, DocumentInfo } from "./sync.ts";

test("a text without an editor goes to the core and follows it", async () => {
  const sent: { version: number; changes: Change[]; group: string | null }[] = [];
  let told = 0;
  const plain = new PlainText({
    me: "me",
    version: 1,
    text: "one two three",
    channel: {
      edit: async (version, changes, group) => {
        sent.push({ version, changes, group });
        return { version: version + 1 };
      },
      get: async () => ({ version: 9, text: "again" }) as DocumentInfo,
    },
    onChange: () => (told += 1),
  });
  plain.set("one 2 three", "cell");
  plain.set("one 2 three", "cell");
  assert.deepEqual(sent, [{ version: 1, changes: [{ from: 4, to: 7, insert: "2" }], group: "cell" }]);
  assert.equal(told, 0, "its own changes are no news");
  await new Promise((resolve) => setTimeout(resolve));
  assert.ok(plain.sync.settled);
  const changes = [
    { from: 0, to: 3, insert: "1" },
    { from: 6, to: 11, insert: "3" },
  ];
  plain.sync.remote({ id: 1, version: 3, changes, origin: "undo", source: null, dirty: true });
  assert.equal(plain.text, "1 2 3");
  await plain.sync.resync();
  assert.equal(plain.text, "again");
  assert.equal(told, 2);
});
