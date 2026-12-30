import assert from "node:assert/strict";
import { test } from "node:test";

import { iconFor, type IconSet, symbolIconFor } from "./iconSet.ts";

const set: IconSet = {
  file: "file",
  folder: "folder",
  folderOpen: "folder-open",
  names: { "pom.xml": "maven", dockerfile: "docker" },
  extensions: { ts: "typescript", "d.ts": "types", xml: "xml" },
  folders: { src: "src", docs: "docs" },
  symbols: { class: "symbol-class" },
  pictures: { src: "", "src-open": "", docs: "" },
};

test("a file has the icon of its name, else of its longest ending", () => {
  const names = ["pom.xml", "a.xml", "Dockerfile", "a.d.ts", "a.b.TS", "README", "constructor", "a.toString"];
  assert.deepEqual(names.map((name) => iconFor(set, name, false, false)), ["maven", "xml", "docker", "types", "typescript", "file", "file", "file"]);
});

test("a folder shows open where the set can", () => {
  assert.equal(iconFor(set, "src", true, true), "src-open");
  assert.equal(iconFor(set, "docs", true, true), "docs");
  assert.equal(iconFor(set, "other", true, true), "folder-open");
  assert.equal(iconFor(set, "other", true, false), "folder");
});

test("a symbol the set does not know is left to the platform", () => {
  assert.deepEqual(["class", "method", "constructor"].map((kind) => symbolIconFor(set, kind)), ["symbol-class", null, null]);
});
