import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { test } from "node:test";

const folder = new URL("../keymaps/", import.meta.url);

/** Every key of `scheme` on a system, with its action. */
function keysOf(scheme, system) {
  return Object.entries(scheme.keybindings).flatMap(([action, keys]) =>
    (Array.isArray(keys) ? keys : keys[system]).map((key) => ({
      action,
      key: key.replaceAll("CmdOrCtrl", system === "mac" ? "Cmd" : "Ctrl"),
    })),
  );
}

/** A key with its modifiers in one order, so that the same keys are the same text. */
const plain = (key) =>
  key
    .split(" ")
    .map((stroke) => stroke.split("+").sort().join("+"))
    .join(" ");

for (const file of readdirSync(folder)) {
  const scheme = JSON.parse(readFileSync(new URL(file, folder), "utf8"));
  for (const system of ["mac", "other"]) {
    test(`${file} gives no key twice (${system})`, () => {
      const seen = [];
      for (const { action, key } of keysOf(scheme, system)) {
        const own = plain(key);
        const clash = seen.find(({ other }) => other === own || other.startsWith(`${own} `) || own.startsWith(`${other} `));
        assert.equal(clash, undefined, `${key} of ${action} clashes with ${clash?.action}`);
        seen.push({ action, other: own });
      }
    });
  }
}
