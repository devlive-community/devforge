// How the IDE does on a large project:
//
// `node src/large.measure.ts <project> [<words to look for>] > result.json`
//
// The project is copied first and never written to. Build tools stay out, as they would load what
// the project needs from other computers. `CLICK_HOST` names an optimized host; without it the
// figures are those of a debug build.
import { execFileSync } from "node:child_process";
import { cpSync, constants, mkdtempSync, readFileSync, realpathSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";

import { open } from "./app.ts";

interface Seen {
  /** Requests by method: how long each took, in milliseconds. */
  requests: { method: string; at: number; ms: number }[];
  /** When the index last said something, and what. */
  index: { at: number; state: string; done: number; total: number }[];
}

/** Watches what the page and the core say to each other. */
function watch(): void {
  const seen: Seen = { requests: [], index: [] };
  Object.assign(globalThis, { seen });
  const waiting = new Map<unknown, { method: string; at: number }>();
  const heard = (message: { id?: unknown; method?: string; params?: { state?: string; done?: number; total?: number } }) => {
    const asked = message.method === undefined ? waiting.get(message.id) : undefined;
    if (asked) {
      waiting.delete(message.id);
      seen.requests.push({ method: asked.method, at: Math.round(asked.at), ms: performance.now() - asked.at });
    }
    if (message.method === "index/changed") {
      const { state = "", done = 0, total = 0 } = message.params ?? {};
      seen.index.push({ at: performance.now(), state, done, total });
    }
  };
  const Source = globalThis.EventSource;
  globalThis.EventSource = class extends Source {
    constructor(url: string | URL) {
      super(url);
      this.addEventListener("message", (event) => {
        try {
          const { json } = JSON.parse(String(event.data));
          heard(typeof json === "string" ? JSON.parse(json) : json);
        } catch {
          // Bytes of a terminal or a file.
        }
      });
    }
  };
  const send = globalThis.fetch;
  globalThis.fetch = (input, init) => {
    if (typeof init?.body === "string") {
      try {
        const { id, method } = JSON.parse(init.body);
        if (id !== undefined && method) waiting.set(id, { method, at: performance.now() });
      } catch {
        // Not a message.
      }
    }
    return send(input, init);
  };
}

/** The memory of the process and those it started, in megabytes. */
function memory(pid: number): { host: number; plugins: number } {
  const rows = execFileSync("ps", ["-axo", "pid=,ppid=,rss="], { encoding: "utf8" })
    .trim()
    .split("\n")
    .map((row) => row.trim().split(/\s+/).map(Number) as [number, number, number]);
  const below = (parent: number): number => rows.filter(([, of]) => of === parent).reduce((sum, [own, , size]) => sum + size + below(own), 0);
  const own = rows.find(([id]) => id === pid)?.[2] ?? 0;
  return { host: Math.round(own / 1024), plugins: Math.round(below(pid) / 1024) };
}

const spread = (all: number[]) => {
  const sorted = [...all].sort((a, b) => a - b);
  const at = (part: number) => Math.round((sorted[Math.min(sorted.length - 1, Math.floor(sorted.length * part))] ?? 0) * 10) / 10;
  return { median: at(0.5), p95: at(0.95), most: at(1) };
};

const [from, words = "TODO"] = process.argv.slice(2);
if (!from) throw new Error("large.measure.ts <project> [<words to look for>]");
const folder = realpathSync(mkdtempSync(join(tmpdir(), "devforge-large-")));
const project = join(folder, basename(from));
cpSync(from, project, { recursive: true, mode: constants.COPYFILE_FICLONE, verbatimSymlinks: true });
const files = execFileSync("git", ["-c", "core.quotepath=off", "ls-files"], { cwd: project, encoding: "utf8", maxBuffer: 1 << 28 }).trim().split("\n");
const largest = (ending: string) =>
  files
    .filter((path) => path.endsWith(ending) && files.filter((other) => basename(other) === basename(path)).length === 1)
    .map((path) => ({ path, size: statSync(join(project, path)).size }))
    .sort((a, b) => b.size - a.size)[0]?.path;

const begun = performance.now();
const app = await open({}, { project, before: watch, without: ["maven", "gradle"] });
const { page, host } = app;
const result: Record<string, unknown> = { files: files.length, shown: Math.round(performance.now() - begun) };
try {
  const seen = () => page.evaluate(() => (globalThis as unknown as { seen: Seen }).seen);
  await page.getByRole("treeitem").first().waitFor();
  result.tree = Math.round(performance.now() - begun);
  // Ready, and silent for a while: plugins that come later have more to index.
  await page.waitForFunction(
    () => {
      const last = (globalThis as unknown as { seen: Seen }).seen.index.at(-1);
      return last?.state === "ready" && performance.now() - last.at > 5000;
    },
    undefined,
    { timeout: 600_000, polling: 250 },
  );
  const { index } = await seen();
  result.indexed = { ms: Math.round(index.at(-1)?.at ?? 0), files: Math.max(...index.map(({ total }) => total)) };
  result.memory = memory(host.pid ?? 0);

  const typed: Record<string, unknown> = {};
  for (const ending of [".java", ".ts", ".vue"]) {
    const path = largest(ending);
    if (!path) continue;
    await page.keyboard.press("Escape");
    await page.getByRole("menubar").getByRole("menuitem", { name: "Navigate", exact: true }).click();
    await page.getByRole("menu").getByRole("menuitem").filter({ has: page.getByText("Search Everywhere…", { exact: true }) }).click();
    let since = performance.now();
    await page.getByPlaceholder(/^Type to search/).fill(basename(path));
    await page.getByRole("option", { name: basename(path) }).first().waitFor();
    const found = Math.round(performance.now() - since);
    since = performance.now();
    await page.getByRole("option", { name: basename(path) }).first().click();
    await page.getByRole("tab", { name: basename(path) }).first().waitFor();
    await page.locator(".cm-line:visible").nth(3).waitFor();
    const opened = Math.round(performance.now() - since);
    await page.waitForTimeout(3000);
    await page.locator(".cm-line:visible").nth(3).click();
    await page.keyboard.press("End");
    // From the key to the frame after the change, as the page itself sees it.
    await page.evaluate(() => {
      const keys: number[] = [];
      Object.assign(globalThis, { keys });
      document.addEventListener(
        "keydown",
        () => {
          const at = performance.now();
          requestAnimationFrame(() => setTimeout(() => keys.push(performance.now() - at)));
        },
        true,
      );
    });
    for (const letter of " // measuring how long typing takes in here") {
      await page.keyboard.press(letter === " " ? "Space" : letter);
      await page.waitForTimeout(60);
    }
    const keys = await page.evaluate(() => (globalThis as unknown as { keys: number[] }).keys);
    typed[ending] = { path, lines: readFileSync(join(project, path), "utf8").split("\n").length, found, opened, typing: spread(keys) };
  }
  result.editing = typed;

  await page.getByRole("menubar").getByRole("menuitem", { name: "Edit", exact: true }).click();
  await page.getByRole("menu").getByRole("menuitem").filter({ has: page.getByText("Find in Files…", { exact: true }) }).click();
  const since = (await seen()).requests.length;
  await page.getByPlaceholder("Text to find").fill(words);
  await page.waitForTimeout(4000);
  const { requests } = await seen();
  result.find = requests.slice(since).filter(({ method }) => method.startsWith("search/")).map(({ method, ms }) => ({ method, ms: Math.round(ms) }));

  const by = new Map<string, number[]>();
  for (const { method, ms } of requests) by.set(method, [...(by.get(method) ?? []), ms]);
  result.slowest = [...by]
    .map(([method, all]) => ({ method, count: all.length, ...spread(all) }))
    .sort((a, b) => b.most - a.most)
    .slice(0, 25);
  result.memoryAfter = memory(host.pid ?? 0);
} finally {
  await app.close().catch((error: unknown) => console.error(String(error)));
  rmSync(folder, { recursive: true, force: true, maxRetries: 5 });
}
console.log(JSON.stringify(result, null, 2));
