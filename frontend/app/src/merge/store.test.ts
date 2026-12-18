import assert from "node:assert/strict";
import { test } from "node:test";

import { finishMerge, mergeRequest, showMerge, useMerge } from "./store.ts";

test("a merge needs the text of all three versions", () => {
  assert.equal(mergeRequest(null), null);
  assert.equal(mergeRequest({ ours: { text: "a" }, theirs: { text: "b" } }), null);
  assert.deepEqual(mergeRequest({ ours: { text: "a", title: "Yours" }, base: { text: "" }, theirs: { text: "b" } }), {
    title: "",
    ours: { title: "Yours", text: "a" },
    base: { title: "", text: "" },
    theirs: { title: "", text: "b" },
  });
});

test("the plugin hears what the user applied, or null", async () => {
  const sides = { ours: { text: "a" }, base: { text: "" }, theirs: { text: "b" } };
  const first = showMerge(sides);
  const second = showMerge(sides);
  assert.equal(await first, null);
  finishMerge("merged");
  assert.equal(await second, "merged");
  assert.equal(useMerge.getState().shown, null);
  await assert.rejects(showMerge({}), { code: "merge.invalid" });
});
