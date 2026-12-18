import assert from "node:assert/strict";
import { describe, it } from "node:test";

import { diffLines, linesText, merge3, splitLines, type Region } from "./merge3.ts";

const lines = (text: string) => splitLines(text);

/** What merging gives: each region's text, conflicts as `<ours|theirs>`. */
function merged(base: string, ours: string, theirs: string): string {
  const [b, o, t] = [lines(base), lines(ours), lines(theirs)];
  return merge3(b, o, t)
    .map((region: Region) => {
      switch (region.kind) {
        case "same":
        case "ours":
        case "both":
          return linesText(o, region.ours);
        case "theirs":
          return linesText(t, region.theirs);
        default:
          return `<${linesText(o, region.ours)}|${linesText(t, region.theirs)}>`;
      }
    })
    .join("");
}

describe("splitLines", () => {
  it("keeps line breaks so the text joins back", () => {
    assert.deepEqual(splitLines("a\nb"), ["a\n", "b"]);
    assert.deepEqual(splitLines("a\n"), ["a\n"]);
    assert.deepEqual(splitLines(""), []);
  });
});

describe("diffLines", () => {
  it("finds the replaced lines", () => {
    assert.deepEqual(diffLines(["a", "b", "c"], ["a", "x", "c"]), [{ a: { from: 1, to: 2 }, b: { from: 1, to: 2 } }]);
    assert.deepEqual(diffLines([], []), []);
    assert.deepEqual(diffLines(["a"], []), [{ a: { from: 0, to: 1 }, b: { from: 0, to: 0 } }]);
  });

  it("finds several changes apart", () => {
    const hunks = diffLines(["a", "b", "c", "d", "e"], ["a", "B", "c", "e", "f"]);
    assert.deepEqual(hunks, [
      { a: { from: 1, to: 2 }, b: { from: 1, to: 2 } },
      { a: { from: 3, to: 4 }, b: { from: 3, to: 3 } },
      { a: { from: 5, to: 5 }, b: { from: 4, to: 5 } },
    ]);
  });

  it("turns one list into the other", () => {
    const a = "the quick brown fox jumps over the lazy dog".split(" ");
    const b = "a quick red fox leaps over lazy dogs today".split(" ");
    let out: string[] = [];
    let at = 0;
    for (const hunk of diffLines(a, b)) {
      out = out.concat(a.slice(at, hunk.a.from), b.slice(hunk.b.from, hunk.b.to));
      at = hunk.a.to;
    }
    assert.deepEqual(out.concat(a.slice(at)), b);
  });
});

describe("merge3", () => {
  it("takes changes made on one side only", () => {
    assert.equal(merged("a\nb\nc\n", "A\nb\nc\n", "a\nb\nC\n"), "A\nb\nC\n");
  });

  it("takes changes both sides made alike", () => {
    const regions = merge3(lines("a\nb\n"), lines("a\nx\n"), lines("a\nx\n"));
    assert.deepEqual(regions.map((r) => r.kind), ["same", "both"]);
  });

  it("marks changes both sides made differently", () => {
    assert.equal(merged("a\nb\nc\n", "a\nours\nc\n", "a\ntheirs\nc\n"), "a\n<ours\n|theirs\n>c\n");
  });

  it("marks insertions at the same place on both sides", () => {
    assert.equal(merged("a\n", "a\nx\n", "a\ny\n"), "a\n<x\n|y\n>");
  });

  it("keeps insertion and deletion on both sides when they are apart", () => {
    assert.equal(merged("1\n2\n3\n4\n5\n", "1\n2\nnew\n3\n4\n5\n", "1\n2\n3\n4\n"), "1\n2\nnew\n3\n4\n");
  });

  it("merges a change of one side next to a deletion of the other as a conflict", () => {
    assert.equal(merged("a\nb\nc\n", "a\nB\nc\n", "a\nc\n"), "a\n<B\n|>c\n");
  });

  it("handles texts with no base", () => {
    assert.equal(merged("", "x\n", "y\n"), "<x\n|y\n>");
    assert.equal(merged("", "x\n", "x\n"), "x\n");
  });

  it("covers every line of each text, in order", () => {
    const base = lines("1\n2\n3\n4\n5\n6\n7\n8\n");
    const ours = lines("1\nA\n3\n4\n5\n6\nB\n8\n");
    const theirs = lines("0\n1\n2\n3\nC\n5\n6\n7\n");
    const regions = merge3(base, ours, theirs);
    for (const key of ["base", "ours", "theirs"] as const) {
      let at = 0;
      for (const region of regions) {
        assert.equal(region[key].from, at);
        at = region[key].to;
      }
      assert.equal(at, { base, ours, theirs }[key].length);
    }
    assert.equal(regions.some((r) => r.kind === "conflict"), false);
  });

  it("treats an insertion next to a deletion of the other side as a conflict", () => {
    assert.equal(merged("1\n2\n", "1\n2\n3\n", "1\n"), "1\n<2\n3\n|>");
  });
});
