import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

/** @param {string} path */
const read = (path) => JSON.parse(readFileSync(new URL(path, import.meta.url), "utf8"));

test("the vendored xterm.js is the version package.json pins", () => {
  const pinned = read("../package.json").devDependencies;
  const vendored = read("../ui/vendor/versions.json");
  for (const name of ["@xterm/xterm", "@xterm/addon-fit"]) {
    assert.equal(vendored[name], pinned[name], `${name}: run \`pnpm vendor\``);
  }
});
