// Copies the parts of the pdf.js release the page loads into ui/vendor, so the plugin package
// carries them. Run after changing its version in package.json: `pnpm vendor`. The build for
// older browsers is taken, since the system's web view may be one, and the JavaScript versions
// of its image decoders, since the page allows no WebAssembly.

import { copyFileSync, cpSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = dirname(dirname(fileURLToPath(import.meta.url)));
const from = dirname(createRequire(join(root, "package.json")).resolve("pdfjs-dist/package.json"));
const target = join(root, "ui", "vendor");
rmSync(target, { recursive: true, force: true });
mkdirSync(join(target, "decoders"), { recursive: true });
for (const name of ["pdf.min.mjs", "pdf.worker.min.mjs"]) copyFileSync(join(from, "legacy", "build", name), join(target, name));
for (const folder of ["cmaps", "standard_fonts"]) cpSync(join(from, folder), join(target, folder), { recursive: true });
for (const name of ["jbig2_nowasm_fallback.js", "openjpeg_nowasm_fallback.js", "LICENSE_JBIG2", "LICENSE_OPENJPEG", "LICENSE_PDFJS_JBIG2", "LICENSE_PDFJS_OPENJPEG"]) {
  copyFileSync(join(from, "wasm", name), join(target, "decoders", name));
}
copyFileSync(join(from, "LICENSE"), join(target, "LICENSE"));
const { version } = JSON.parse(readFileSync(join(from, "package.json"), "utf8"));
writeFileSync(join(target, "versions.json"), `${JSON.stringify({ "pdfjs-dist": version }, null, 2)}\n`);
