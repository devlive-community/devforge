// Tells DevForge's test tree about each test of a run: a line of `##devforge-test` and JSON.
// One file for three runners: Node.js, named by DEVFORGE_TESTS, takes a function of its events,
// Vitest and Jest take a class.
import { realpathSync } from "node:fs";
import { relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const write = process.stdout.write.bind(process.stdout);
const tell = (event) => write(`##devforge-test ${JSON.stringify(event)}\n`);
const shown = (value) => (value === undefined ? undefined : typeof value === "string" ? value : (JSON.stringify(value, null, 2) ?? String(value)));
// eslint-disable-next-line no-control-regex
const plain = (text) => text?.replace(/\u001b\[[0-9;]*m/g, "");

// The IDE knows files by the project's path, which may lead through links the runners resolve.
const root = process.env.DEVFORGE_ROOT || process.cwd();
const real = (() => {
  try {
    return realpathSync.native(root);
  } catch {
    return root;
  }
})();
function known(file) {
  const path = file.startsWith("file:") ? fileURLToPath(file) : resolve(file);
  const inner = relative(real, path);
  return inner.startsWith("..") ? path : resolve(root, inner);
}

/** What is told of a failure. */
function failure(error) {
  if (!error) return {};
  const cause = error.cause && typeof error.cause === "object" ? error.cause : error;
  const text = plain(String(cause.message ?? error.message ?? error));
  const told = { message: text.split("\n")[0], trace: plain(cause.stack ?? error.stack ?? text) };
  if ("expected" in cause && "actual" in cause) {
    told.expected = plain(shown(cause.expected));
    told.actual = plain(shown(cause.actual));
  }
  return told;
}

const NUL = "\u0000";
const suites = new Set();
const failed = new Set();

/** Opens the file's node, and those of the suites a test is in. */
function open(file, names) {
  let id = "";
  [relative(root, file), ...names].forEach((name, depth) => {
    const parent = id || undefined;
    id = id ? id + NUL + name : file;
    if (suites.has(id)) return;
    suites.add(id);
    tell({ event: "started", id, parent, name, kind: "suite", location: { path: file, names: names.slice(0, depth) } });
  });
  return id;
}

function report(path, names, name, status, millis, error) {
  const file = known(path);
  const parent = open(file, names);
  const id = parent + NUL + name;
  // A test with tests of its own was opened for them.
  if (!suites.delete(id)) {
    tell({ event: "started", id, parent, name, kind: "test", location: { path: file, names: [...names, name] } });
  }
  tell({ event: "finished", id, status, millis: Math.max(0, Math.round(millis ?? 0)), ...(status === "failed" ? failure(error) : {}) });
  if (status !== "failed") return;
  const parts = id.split(NUL);
  for (let n = parts.length - 1; n > 0; n -= 1) failed.add(parts.slice(0, n).join(NUL));
}

function end() {
  for (const id of [...suites].reverse()) tell({ event: "finished", id, status: failed.has(id) ? "failed" : "passed" });
  suites.clear();
}

/** Node.js tells of a test when it starts and ends, and of a suite after its tests. */
async function* node(source) {
  const paths = new Map();
  for await (const { type, data } of source) {
    if (type === "test:stdout" || type === "test:stderr") yield data.message;
    if (!data?.file) continue;
    if (type === "test:start") {
      const path = paths.get(data.file) ?? [];
      path.length = data.nesting;
      path[data.nesting] = data.name;
      paths.set(data.file, path);
    }
    if ((type === "test:pass" || type === "test:fail") && data.details?.type !== "suite") {
      const names = (paths.get(data.file) ?? []).slice(0, data.nesting);
      const left = data.skip !== undefined || data.todo !== undefined;
      const status = left ? "skipped" : type === "test:pass" ? "passed" : "failed";
      report(data.file, names, data.name, status, data.details?.duration_ms, data.details?.error);
    }
  }
  end();
}

const STATUS = { passed: "passed", pass: "passed", failed: "failed", fail: "failed" };

class Reporter {
  // Jest: a file at a time.
  onTestResult(_test, result) {
    const file = result.testFilePath;
    for (const line of result.console ?? []) write(`${line.message}\n`);
    if (result.testExecError || (result.failureMessage && result.testResults.length === 0)) {
      const error = result.testExecError ?? { message: result.failureMessage };
      report(file, [], relative(root, known(file)), "failed", 0, error);
    }
    for (const one of result.testResults) {
      const text = one.failureMessages?.[0] ?? "";
      const matched = one.failureDetails?.[0]?.matcherResult;
      const error = { message: text, stack: text, ...(matched && "expected" in matched ? { expected: matched.expected, actual: matched.actual } : {}) };
      report(file, one.ancestorTitles, one.title, STATUS[one.status] ?? "skipped", one.duration, error);
    }
  }
  onRunComplete() {
    end();
  }
  getLastError() {}

  // Vitest, any version.
  onUserConsoleLog(log) {
    write(log.content);
  }
  // Vitest 3 and later: a test at a time.
  onTestRunStart() {
    this.live = true;
  }
  onTestCaseResult(test) {
    const names = [];
    for (let at = test.parent; at?.type === "suite"; at = at.parent) names.unshift(at.name);
    const { state, errors } = test.result();
    report(test.module.moduleId, names, test.name, STATUS[state] ?? "skipped", test.diagnostic()?.duration, errors?.[0]);
  }
  onTestRunEnd(modules, errors) {
    for (const module of modules) this.broken(module.moduleId, module.errors()[0]);
    this.finish(errors);
  }
  // Vitest before: all at the end.
  onFinished(files = [], errors = []) {
    if (this.live) return;
    const walk = (task, names) => {
      if (task.type === "suite") {
        for (const inner of task.tasks) walk(inner, [...names, task.name]);
      } else {
        report(task.file.filepath, names, task.name, STATUS[task.result?.state] ?? "skipped", task.result?.duration, task.result?.errors?.[0]);
      }
    };
    for (const file of files) {
      this.broken(file.filepath, file.result?.errors?.[0]);
      for (const task of file.tasks) walk(task, []);
    }
    this.finish(errors);
  }
  broken(file, error) {
    if (error) report(file, [], relative(root, known(file)), "failed", 0, error);
  }
  finish(errors = []) {
    for (const error of errors) write(`${error.stack ?? error.message ?? error}\n`);
    end();
  }
}

export default process.env.DEVFORGE_TESTS === "node" ? node : Reporter;
