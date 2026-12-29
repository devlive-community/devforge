import assert from "node:assert/strict";
import { test } from "node:test";

import { MOST_FILES, keptPreviews, layoutOf, toggled, withPreview, type KeptPreviews } from "./layoutModel.ts";

test("a file is shown as last chosen, else as its kind, else as text", () => {
  const kept = withPreview({}, "/p/a.md", { layout: "below" });
  assert.equal(layoutOf(kept, { ".md": "only" }, "/p/a.md"), "below");
  assert.equal(layoutOf(kept, { ".md": "only" }, "/p/B.MD"), "only");
  assert.equal(layoutOf(kept, { ".md": "sideways" }, "/p/b.md"), "editor");
  assert.equal(layoutOf(kept, undefined, "/p/b.md"), "editor");
});

test("showing a preview again gives the layout it had", () => {
  let kept: KeptPreviews = {};
  assert.equal(toggled(kept, {}, "/p/a.md"), "beside");
  assert.equal(toggled(kept, { ".md": "below" }, "/p/a.md"), "editor");
  kept = withPreview(kept, "/p/a.md", { layout: "only" });
  assert.equal(toggled(kept, {}, "/p/a.md"), "editor");
  kept = withPreview(kept, "/p/a.md", { layout: "editor" });
  assert.equal(toggled(kept, {}, "/p/a.md"), "only");
});

test("a size does not choose a layout, and the files changed last are kept", () => {
  let kept = withPreview({}, "/p/a.md", { share: 0.3 });
  assert.equal(layoutOf(kept, { ".md": "below" }, "/p/a.md"), "below");
  for (let i = 0; i < MOST_FILES; i += 1) kept = withPreview(kept, `/p/${i}.md`, { layout: "beside" });
  assert.equal(Object.keys(kept).length, MOST_FILES);
  assert.equal(kept["/p/a.md"], undefined);
});

test("what is not understood is left out", () => {
  assert.deepEqual(keptPreviews({ a: { layout: "x", share: 9 }, b: { layout: "only", last: "only" }, c: 1 }), {
    a: { share: 0.85 },
    b: { layout: "only", last: "only" },
    c: {},
  });
  assert.deepEqual(keptPreviews(null), {});
});
