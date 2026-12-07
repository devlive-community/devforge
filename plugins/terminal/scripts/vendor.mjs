// Copies the xterm.js release files the panel loads into ui/vendor, so the plugin package
// carries them. Run after changing their versions in package.json: `pnpm vendor`.

import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = dirname(dirname(fileURLToPath(import.meta.url)));
const require = createRequire(join(root, "package.json"));
const target = join(root, "ui", "vendor");
mkdirSync(target, { recursive: true });

/** The folder of an installed package. @param {string} name */
const folder = (name) => dirname(require.resolve(`${name}/package.json`));
const xterm = folder("@xterm/xterm");
const fit = folder("@xterm/addon-fit");

/** @type {[string, string][]} */
const files = [
  [join(xterm, "lib", "xterm.mjs"), "xterm.mjs"],
  [join(xterm, "css", "xterm.css"), "xterm.css"],
  [join(xterm, "LICENSE"), "LICENSE"],
  [join(fit, "lib", "addon-fit.mjs"), "addon-fit.mjs"],
];
for (const [from, to] of files) copyFileSync(from, join(target, to));

// The release files point at source maps the package does not carry.
for (const file of ["xterm.mjs", "addon-fit.mjs"]) {
  const path = join(target, file);
  writeFileSync(path, readFileSync(path, "utf8").replace(/\n\/\/# sourceMappingURL=.*\s*$/, "\n"));
}

// Types for checking the panel against them; the page never loads these.
writeFileSync(join(target, "xterm.d.mts"), 'export * from "@xterm/xterm";\n');
writeFileSync(join(target, "addon-fit.d.mts"), 'export * from "@xterm/addon-fit";\n');

/** @param {string} dir */
const version = (dir) => JSON.parse(readFileSync(join(dir, "package.json"), "utf8")).version;
writeFileSync(
  join(target, "versions.json"),
  `${JSON.stringify({ "@xterm/xterm": version(xterm), "@xterm/addon-fit": version(fit) }, null, 2)}\n`,
);
