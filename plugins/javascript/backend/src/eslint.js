// Runs a project's own ESLint for the JavaScript plugin, which starts this with Node.js:
// `node -e <this> <eslint's folder> <flat|rc>` in the folder of the configuration. A line of
// input is a file's path as JSON; the answer is a line of `MARK` and JSON, `{messages}` or
// `{error}`. What a configuration prints goes to the error output.
const MARK = "\u0001devforge ";
const [folder, kind] = process.argv.slice(1);
const answer = process.stdout.write.bind(process.stdout);
process.stdout.write = process.stderr.write.bind(process.stderr);

// Ends by itself when nothing was asked for a while; the plugin starts another when needed.
const IDLE = 5 * 60 * 1000;
let idle = setTimeout(() => process.exit(0), IDLE);

let linter;
async function load() {
  const api = require(folder);
  const Linter = api.loadESLint ? await api.loadESLint({ useFlatConfig: kind === "flat" }) : api.ESLint;
  return new Linter({ cwd: process.cwd() });
}

async function check(path) {
  linter ??= load();
  const eslint = await linter;
  if (await eslint.isPathIgnored(path)) return { messages: [] };
  const [result] = await eslint.lintFiles([path]);
  return { messages: result ? result.messages : [] };
}

let last = Promise.resolve();
require("node:readline")
  .createInterface({ input: process.stdin })
  .on("line", (line) => {
    clearTimeout(idle);
    last = last
      .then(() => check(JSON.parse(line)))
      .catch((error) => {
        linter = undefined;
        return { error: String((error && error.message) || error) };
      })
      .then((outcome) => {
        answer(`${MARK}${JSON.stringify(outcome)}\n`);
        clearTimeout(idle);
        idle = setTimeout(() => process.exit(0), IDLE);
      });
  })
  .on("close", () => process.exit(0));
