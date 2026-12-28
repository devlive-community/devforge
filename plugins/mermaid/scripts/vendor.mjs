// Copies the Mermaid release the page loads into ui/vendor, so the plugin package carries it.
// Run after changing its version in package.json: `pnpm vendor`. The one-file build is taken:
// it opens no other files, and its notices of what is inside it are at its start.

import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = dirname(dirname(fileURLToPath(import.meta.url)));
const from = dirname(createRequire(join(root, "package.json")).resolve("mermaid/package.json"));
const target = join(root, "ui", "vendor");
mkdirSync(target, { recursive: true });
copyFileSync(join(from, "dist", "mermaid.min.js"), join(target, "mermaid.min.js"));
copyFileSync(join(from, "LICENSE"), join(target, "LICENSE"));
copyFileSync(join(from, "THIRD_PARTY_NOTICES"), join(target, "THIRD_PARTY_NOTICES"));
const { version } = JSON.parse(readFileSync(join(from, "package.json"), "utf8"));
writeFileSync(join(target, "versions.json"), `${JSON.stringify({ mermaid: version }, null, 2)}\n`);
