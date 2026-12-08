// Editor hot paths in the page: highlighting while typing, rebasing local typing over a
// change from elsewhere, and moving decorations. Run by `cargo xtask bench`, which compares
// the results with `perf-budgets.toml`; by hand:
//
//   node bench/editor.bench.ts --grammar <java grammar> --out results.json [--quick]
//
// Every benchmark is warmed up, then timed in samples; a sample of a fast operation runs it
// many times and divides, so the clock's resolution does not matter.

import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { dirname } from "node:path";
import { parseArgs } from "node:util";
import { ChangeSet } from "@codemirror/state";

import { mapLayer, type Highlight } from "../src/decorations.ts";
import { DocumentSync, type ChangedParams } from "../src/sync.ts";
import { Registry, type LineState, type RawGrammar } from "../src/textmate/tokenizer.ts";

interface Result {
  id: string;
  meanNs: number;
  p95Ns: number;
  samples: number;
}

const { values } = parseArgs({
  options: {
    grammar: { type: "string" },
    out: { type: "string" },
    quick: { type: "boolean", default: false },
  },
});
const warmupMs = values.quick ? 200 : 1000;
const measureMs = values.quick ? 500 : 3000;
/** Each sample should take about this long. */
const sampleMs = 5;

function bench(id: string, run: () => void): Result {
  const warmupEnd = performance.now() + warmupMs;
  let calls = 0;
  while (performance.now() < warmupEnd) {
    run();
    calls += 1;
  }
  const perCall = warmupMs / Math.max(calls, 1);
  const batch = Math.max(1, Math.floor(sampleMs / Math.max(perCall, 1e-6)));
  const samples: number[] = [];
  const end = performance.now() + measureMs;
  while (performance.now() < end || samples.length < 10) {
    const start = performance.now();
    for (let i = 0; i < batch; i += 1) run();
    samples.push(((performance.now() - start) * 1e6) / batch);
  }
  samples.sort((a, b) => a - b);
  const meanNs = samples.reduce((sum, value) => sum + value, 0) / samples.length;
  const p95Ns = samples[Math.min(samples.length - 1, Math.floor(samples.length * 0.95))] ?? meanNs;
  const result = { id, meanNs, p95Ns, samples: samples.length };
  console.log(`${id.padEnd(48)} mean ${format(meanNs).padStart(10)}  p95 ${format(p95Ns).padStart(10)}`);
  return result;
}

function format(ns: number): string {
  if (ns >= 1e6) return `${(ns / 1e6).toFixed(2)} ms`;
  if (ns >= 1e3) return `${(ns / 1e3).toFixed(2)} µs`;
  return `${ns.toFixed(1)} ns`;
}

/** A Java source of `lines` lines, the same shape as the core's benchmark document. */
function corpus(lines: number): string[] {
  const out: string[] = [];
  for (let i = 0; i < lines; i += 1) {
    switch (i % 8) {
      case 0:
        out.push(`public class Sample${i} {`);
        break;
      case 1:
        out.push("    // 计算总和 — sums the values");
        break;
      case 2:
        out.push(`    private int value${i} = ${i};`);
        break;
      case 3:
        out.push(`    public int compute${i}(int x) {`);
        break;
      case 4:
        out.push(`        return x * value${i} + "文本".length();`);
        break;
      case 5:
        out.push("    }");
        break;
      case 6:
        out.push("");
        break;
      default:
        out.push("}");
    }
  }
  return out;
}

const results: Result[] = [];

// Highlighting: the whole document once (opening a file), and one line (a keystroke).
if (values.grammar) {
  const grammar = JSON.parse(readFileSync(values.grammar, "utf8")) as RawGrammar;
  const registry = new Registry();
  registry.add(grammar);
  const initial = registry.initial(grammar.scopeName);
  if (!initial) throw new Error(`grammar ${grammar.scopeName} has no initial state`);
  const lines = corpus(10_000);
  const tokenizeAll = () => {
    let state: LineState = initial;
    for (const line of lines) state = registry.tokenizeLine(line, state).state;
  };
  results.push(bench("editor-web/tokenize_java_10k_lines", tokenizeAll));
  // The state before a method body line, as when typing inside a method.
  let before: LineState = initial;
  for (const line of lines.slice(0, 4)) before = registry.tokenizeLine(line, before).state;
  const typed = '        return x * value4 + "文本".length() + 1;';
  results.push(bench("editor-web/tokenize_line_java", () => registry.tokenizeLine(typed, before)));
}

// Rebasing: 100 characters typed and not yet confirmed, then a change from elsewhere arrives.
{
  const length = 4_000_000;
  let version = 1;
  const sync = new DocumentSync({
    me: "w1",
    version,
    // The batch stays on its way, so every remote change is rebased over it.
    channel: { edit: () => new Promise(() => {}), get: () => new Promise(() => {}) },
    view: { apply: () => {}, reset: () => {}, length: () => length },
  });
  let typed = ChangeSet.empty(length);
  for (let i = 0; i < 100; i += 1) {
    const at = 1_000_000 + i;
    typed = typed.compose(ChangeSet.of([{ from: at, insert: "x" }], typed.newLength));
  }
  sync.local(typed, "typing");
  const remote = (): ChangedParams => {
    version += 1;
    return { id: 1, version, source: "w2", origin: "user", dirty: true, changes: [{ from: 10, to: 10, insert: "y" }] };
  };
  results.push(bench("editor-web/rebase_remote_change_100_local", () => sync.remote(remote())));
}

// Decorations: a highlight layer for a large file moved over local typing.
{
  const highlights: Highlight[] = [];
  for (let i = 0; i < 5_000; i += 1) highlights.push({ from: i * 40, to: i * 40 + 6, style: "keyword" });
  const local = ChangeSet.of([{ from: 100_000, insert: "abc" }], 200_000);
  const params = { id: 1, layer: "semantic", version: 1, highlights, diagnostics: [] };
  results.push(bench("editor-web/map_layer_5k_highlights", () => mapLayer(params, local)));
}

if (values.out) {
  mkdirSync(dirname(values.out), { recursive: true });
  writeFileSync(values.out, `${JSON.stringify({ benchmarks: results }, null, 2)}\n`);
}
