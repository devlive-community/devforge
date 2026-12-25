// Formats files with a project's own Prettier for the JavaScript plugin, which starts this with
// Node.js: `node -e <this> <Prettier's folder>` in the folder it is installed for. A line of
// input is `{path, text}`; the answer is a line of `MARK` and JSON: `{text}`, `{ignored}` for a
// file Prettier leaves alone, `{syntax}` for one it cannot read, or `{error}`.
const MARK = "\u0001devforge ";
const path = require("node:path");
const [folder] = process.argv.slice(1);
const answer = process.stdout.write.bind(process.stdout);
process.stdout.write = process.stderr.write.bind(process.stderr);

// Ends by itself when nothing was asked for a while; the plugin starts another when needed.
const IDLE = 5 * 60 * 1000;
let idle = setTimeout(() => process.exit(0), IDLE);

async function format({ path: file, text }) {
  const prettier = require(folder);
  await prettier.clearConfigCache();
  const info = await prettier.getFileInfo(file, { ignorePath: path.join(process.cwd(), ".prettierignore"), resolveConfig: true });
  if (info.ignored || !info.inferredParser) return { ignored: true };
  const options = await prettier.resolveConfig(file, { editorconfig: true });
  try {
    return { text: await prettier.format(text, { ...options, filepath: file }) };
  } catch (error) {
    if (error && error.loc) return { syntax: true };
    throw error;
  }
}

let last = Promise.resolve();
require("node:readline")
  .createInterface({ input: process.stdin })
  .on("line", (line) => {
    clearTimeout(idle);
    last = last
      .then(() => format(JSON.parse(line)))
      .catch((error) => ({ error: String((error && error.message) || error) }))
      .then((outcome) => {
        answer(`${MARK}${JSON.stringify(outcome)}\n`);
        clearTimeout(idle);
        idle = setTimeout(() => process.exit(0), IDLE);
      });
  })
  .on("close", () => process.exit(0));
