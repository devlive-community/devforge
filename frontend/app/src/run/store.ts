// The window's run configurations and executions: kept current from `run/execution` and
// `run/output`, and the menu's run commands (`run/command`).

import { RequestFailed, type DfpError } from "@devforge/protocol";
import { toast } from "@devforge/ui";
import { create } from "zustand";

import { boot } from "../boot.ts";
import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { loadNamespaces } from "../i18n.ts";
import i18next from "i18next";

import { activeTab } from "../editor/layout.ts";
import { activeCommands, openFile, sendTyping, useEditor } from "../editor/store.ts";
import { command as debugCommand, currentSession, reloadClasses, sendBreakpoints } from "../debug/store.ts";
import { openToolWindow } from "../workbench/openToolWindow.ts";
import { connectCoverage } from "./coverageStore.ts";
import { connectLinks, forgetPlaces } from "./linkStore.ts";
import { startedBy } from "./group.ts";
import { EMPTY_OUTPUT, append, isActive, upsert, type BuildAction, type Execution, type Output, type RunMode, type Stream } from "./model.ts";
import { lastResults, locationKey, type TestResult } from "./results.ts";
import { upsertNode, type TestEnd, type TestNode } from "./tests.ts";

/** A run configuration type (`run/types`). */
export interface RunType {
  id: string;
  plugin: string;
  title: string;
  description: string | null;
  icon: string | null;
  schema: Record<string, unknown>;
  /** Whose texts the schema names. */
  schemaPlugin: string;
  /** The debugger type that debugs it, if any. */
  debugger?: string | null;
  /** Whether an installed debugger debugs it. */
  debuggable?: boolean;
  /** Whether an installed plugin measures the lines it goes through. */
  coverable?: boolean;
  /** That plugin. */
  measurer?: string | null;
  /** Whether it runs tests. */
  tests?: boolean;
}

export interface Configuration {
  name: string;
  type: string;
  options: Record<string, unknown>;
  /** The execution target it runs on; this computer when none. */
  target?: string;
  /** The configurations that run to their end first, in this order. */
  before?: string[];
  /** The files it takes environment variables from; later ones win. */
  envFiles?: string[];
}

/** A type of execution targets, such as containers. */
export interface TargetType {
  id: string;
  plugin: string;
  title: string;
  description: string | null;
  schema: Record<string, unknown>;
}

/** Where else than on this computer the project's programs can run. */
export interface Target {
  name: string;
  type: string;
  options: Record<string, unknown>;
}

export interface Problem {
  file: string;
  error: { code: string; params?: Record<string, unknown> };
}

interface Listing {
  configurations: Configuration[];
  problems: Problem[];
  /** Made from where the user was (Run Current File) and not saved, newest first. */
  temporary?: Configuration[];
}

interface RunStore {
  types: RunType[];
  targetTypes: TargetType[];
  targets: Target[];
  /** The saved configurations, then the temporary ones. */
  configurations: Configuration[];
  /** The names of the temporary configurations. */
  temporary: string[];
  problems: Problem[];
  /** The configuration the title bar runs. */
  selected: string | null;
  executions: Execution[];
  outputs: Record<number, Output>;
  /** The tests of the executions that run tests, in the order they started. */
  tests: Record<number, TestNode[]>;
  /** By execution, once it ended: the ids of its tests that pass and fail by turns. */
  unsteady: Record<number, string[]>;
  /** The execution the console shows. */
  shown: number | null;
  /** Whether the configurations dialog is open, and the configuration it opens on. */
  editing: { open: boolean; name: string | null };
  /** Whether the dialog to paste output in is open. */
  pasting: boolean;
  /** Why the last start did not happen: there is no SDK to run it with. */
  noSdk: DfpError | null;
}

export const useRun = create<RunStore>()(() => ({
  types: [],
  targetTypes: [],
  targets: [],
  configurations: [],
  temporary: [],
  problems: [],
  selected: null,
  executions: [],
  outputs: {},
  tests: {},
  unsteady: {},
  shown: null,
  editing: { open: false, name: null },
  pasting: false,
  noSdk: null,
}));

const SELECTED_KEY = () => {
  const view = boot().view;
  return `devforge.run.selected:${view.kind === "project" ? view.project.path : ""}`;
};

export async function call<T>(method: string, params: unknown = null): Promise<T> {
  const client = await core();
  if (!client) throw new Error("no core");
  return client.request<T>(method, params);
}

/** Calls `method`, showing a failure as a toast. */
async function attempt<T>(method: string, params: unknown = null): Promise<T | undefined> {
  try {
    return await call<T>(method, params);
  } catch (reason) {
    // The one thing the user can put right at once: a dialog leads there.
    if (reason instanceof RequestFailed && typeof reason.error.params?.sdk === "string") useRun.setState({ noSdk: reason.error });
    else toast({ title: errorText(reason), tone: "danger" });
    return undefined;
  }
}

export function select(name: string | null): void {
  useRun.setState({ selected: name });
  try {
    if (name) localStorage.setItem(SELECTED_KEY(), name);
    else localStorage.removeItem(SELECTED_KEY());
  } catch {
    // Storage may be unavailable; the choice then lasts as long as the page.
  }
}

/** Takes the configurations the core listed, keeping the selection when it is still there. */
export function applyListing(listing: Listing): void {
  const temporary = listing.temporary ?? [];
  const configurations = [...listing.configurations, ...temporary];
  useRun.setState({ configurations, temporary: temporary.map((c) => c.name), problems: listing.problems });
  const { selected } = useRun.getState();
  if (!selected || !configurations.some((c) => c.name === selected)) {
    select(configurations[0]?.name ?? null);
  }
}

export async function loadTypes(): Promise<void> {
  const types = await attempt<RunType[]>("run/types");
  if (!types) return;
  const client = await core();
  if (client) await loadNamespaces(client, types.flatMap((type) => [type.plugin, ...(type.measurer ? [type.measurer] : [])]));
  useRun.setState({ types });
}

export async function loadTargets(): Promise<void> {
  const targetTypes = await attempt<TargetType[]>("run/targetTypes");
  if (!targetTypes) return;
  const client = await core();
  if (client) await loadNamespaces(client, targetTypes.map((type) => type.plugin));
  useRun.setState({ targetTypes });
  const listed = await attempt<{ targets: Target[] }>("run/targets");
  if (listed) useRun.setState({ targets: listed.targets });
}

export async function loadConfigurations(): Promise<void> {
  const listing = await attempt<Listing>("run/configurations");
  if (listing) applyListing(listing);
}

export function openConfigurations(name: string | null = null): void {
  void loadTypes();
  void loadTargets();
  void loadConfigurations();
  useRun.setState({ editing: { open: true, name } });
}

export function closeConfigurations(): void {
  useRun.setState({ editing: { open: false, name: null } });
}

/** Shows the run console in its panel. */
function revealConsole(): void {
  openToolWindow((w) => w.builtin === "run");
}

/** What the core's start requests take for `mode`. */
const flags = (mode: RunMode) => ({ debug: mode === "debug", coverage: mode === "coverage" });

/** Runs the configuration called `name`; `tests`, when given, are the only tests to run. */
export async function run(name: string, mode: RunMode = "run", tests: string[] = []): Promise<void> {
  await sendTyping();
  await sendBreakpoints();
  const execution = await attempt<Execution>("run/start", { name, ...flags(mode), tests });
  if (execution) adopt(execution);
}

/** Shows a run that just started, here or by a plugin (a goal of its tool window). */
function adopt(execution: Execution): void {
  forgetPlaces();
  useRun.setState((state) => {
    // A finished run of it made way in the core.
    const kept = state.executions.filter((e) => e.id === execution.id || e.name !== execution.name || e.note || isActive(e));
    const left = (record: Record<number, unknown>) => Object.entries(record).filter(([id]) => kept.some((e) => String(e.id) === id));
    const outputs = Object.fromEntries(left(state.outputs)) as Record<number, Output>;
    const testsKept = Object.fromEntries(left(state.tests)) as Record<number, TestNode[]>;
    // The core may have told more of it before it answered the request that started it.
    const known = kept.some((e) => e.id === execution.id);
    return { executions: known ? kept : upsert(kept, execution), outputs, tests: testsKept, shown: execution.id };
  });
  revealConsole();
}

/** A file of the module built last, to build it again. */
let builtPath: string | null = null;

/** Builds the module of the active editor's file. */
async function buildModule(): Promise<void> {
  const path = activeTab(useEditor.getState().layout)?.document.path;
  if (!path) {
    toast({ title: i18next.t("run.noEditor") });
    return;
  }
  builtPath = path;
  await build("module");
}

/** Builds, rebuilds, cleans or checks the whole project; `module`: the module built last. */
export async function build(action: BuildAction): Promise<void> {
  if (action === "module" && builtPath === null) return buildModule();
  await sendTyping();
  const execution = await attempt<Execution>("run/build", action === "module" ? { action, path: builtPath } : { action });
  if (execution) adopt(execution);
}

/** Runs (`debug`: debugs) what is at the cursor of the active editor: its main class, its test. */
export async function runHere(debug = false): Promise<void> {
  const tab = activeTab(useEditor.getState().layout);
  const place = activeCommands()?.place();
  const path = tab?.document.path;
  if (!path || !place) {
    toast({ title: i18next.t("run.noEditor") });
    return;
  }
  await runAt({ path, text: place.text, line: place.line, mode: debug ? "debug" : "run" });
}

/** Runs what is at `line` (from 0) of the file at `path`, whose text is read when not given: of the run configuration type `type`, if given. */
export async function runAt(at: { path: string; text?: string; line: number; mode: RunMode; type?: string }): Promise<void> {
  const { mode, ...place } = at;
  await sendTyping();
  await sendBreakpoints();
  const started = await attempt<{ configuration: string; execution: Execution }>("run/startHere", { ...place, ...flags(mode) });
  if (!started) return;
  adopt(started.execution);
  await loadConfigurations();
  select(started.configuration);
}

/** Runs the selected configuration, or asks for one when there is none; `debug` debugs it. */
export async function runSelected(debug = false): Promise<void> {
  await loadConfigurations();
  const { selected } = useRun.getState();
  if (selected) await run(selected, debug ? "debug" : "run");
  else openConfigurations();
}

/** Whether the configuration called `name` can be started in `mode`. */
export function startable(name: string | null, mode: "debug" | "coverage"): boolean {
  const { configurations, types } = useRun.getState();
  // A group can when one of its members can; the others just run.
  const kinds = name === null ? [] : startedBy(name, configurations).map((member) => configurations.find((c) => c.name === member)?.type);
  return types.some((type) => kinds.includes(type.id) && (mode === "debug" ? type.debuggable : type.coverable) === true);
}

export async function stop(id: number): Promise<void> {
  await attempt("run/stop", { execution: id });
}

/** Stops the shown execution, or else the latest that runs. */
export async function stopCurrent(): Promise<void> {
  const { executions, shown } = useRun.getState();
  const current = executions.find((e) => e.id === shown && isActive(e)) ?? [...executions].reverse().find(isActive);
  if (current) await stop(current.id);
  else toast({ title: i18next.t("run.notRunning") });
}

export async function closeExecution(id: number): Promise<void> {
  if (id >= 0) await attempt("run/close", { execution: id });
  useRun.setState((state) => {
    const executions = state.executions.filter((e) => e.id !== id);
    const { [id]: _gone, ...outputs } = state.outputs;
    const { [id]: _goneTests, ...tests } = state.tests;
    const shown = state.shown === id ? (executions[executions.length - 1]?.id ?? null) : state.shown;
    return { executions, outputs, tests, shown };
  });
}

export async function sendInput(id: number, text: string): Promise<void> {
  const sent = await attempt("run/input", { execution: id, text });
  if (sent !== undefined) {
    useRun.setState((state) => ({ outputs: { ...state.outputs, [id]: append(state.outputs[id] ?? EMPTY_OUTPUT, "stdout", text) } }));
  }
}

export function show(id: number): void {
  useRun.setState({ shown: id });
}

/** Notes have ids of their own, below those of the core's executions. */
let noted = 0;

/** Shows `texts` in a tab of the console, where the files they name are links. */
function note(name: string, texts: [Stream, string][]): void {
  const id = --noted;
  const execution: Execution = { id, name, type: "", started: Date.now(), state: "exited", exitCode: null, signal: null, error: null, stopped: false, note: true };
  const output = texts.reduce((all, [stream, text]) => append(all, stream, text), EMPTY_OUTPUT);
  forgetPlaces();
  useRun.setState((state) => ({ executions: [...state.executions, execution], outputs: { ...state.outputs, [id]: output }, shown: id }));
  revealConsole();
}

export function setPasting(pasting: boolean): void {
  useRun.setState({ pasting });
}

export function showPasted(text: string): void {
  setPasting(false);
  note(i18next.t("run.paste.title"), [["stdout", text]]);
}

/** Shows what the threads of `execution` do right now. */
export async function showThreads(execution: Execution): Promise<void> {
  try {
    const { text, deadlock } = await call<{ text: string; deadlock?: string | null }>("run/threads", { execution: execution.id });
    const stuck: [Stream, string][] = deadlock ? [["stderr", `${i18next.t("run.threads.deadlock")}\n\n${deadlock}\n\n`]] : [];
    note(i18next.t("run.threads.title", { name: execution.name }), [...stuck, ["stdout", text]]);
  } catch (reason) {
    // The words are those of the plugin that asked the program.
    const plugin = reason instanceof RequestFailed ? reason.error.params?.plugin : undefined;
    const client = await core();
    if (client && typeof plugin === "string") await loadNamespaces(client, [plugin]).catch(() => {});
    toast({ title: errorText(reason), tone: "danger" });
  }
}

/** Opens where a test of execution `id` is written, as its type's plugin finds it. */
export async function openTest(id: number, node: TestNode): Promise<void> {
  if (node.location === null || node.location === undefined) return;
  const found = await attempt<{ path: string; line?: number | null } | null>("run/locate", { execution: id, location: node.location });
  if (!found?.path) return;
  const line = Math.max((found.line ?? 1) - 1, 0);
  void openFile(found.path, { reveal: { line, from: 0, to: 0 } });
}

/** How often the marks in the editors follow tests that end, at most. */
const RESULTS_EVERY_MS = 200;
let results = new Map<string, TestResult>();
/** The tests of runs before the project was opened, the latest last. */
let pastTests: TestNode[][] = [];
const resultListeners = new Set<() => void>();
let resultsTimer: ReturnType<typeof setTimeout> | null = null;

useRun.subscribe((state, before) => {
  if (state.tests === before.tests || resultsTimer !== null) return;
  resultsTimer = setTimeout(() => {
    resultsTimer = null;
    updateResults();
  }, RESULTS_EVERY_MS);
});

function updateResults(): void {
  results = lastResults(useRun.getState().tests, pastTests);
  for (const listener of resultListeners) listener();
}

async function loadPastTests(): Promise<void> {
  const client = await core();
  pastTests = (await client?.request<TestNode[][]>("run/pastTests", null)) ?? [];
  if (pastTests.length > 0) updateResults();
}

/** How the test a runner puts at `location` last ended; null when it has not. */
export function resultAt(location: unknown): TestResult | null {
  return results.get(locationKey(location)) ?? null;
}

/** Calls `listener` whenever [`resultAt`] may answer otherwise; returns how to stop. */
export function onResults(listener: () => void): () => void {
  resultListeners.add(listener);
  return () => resultListeners.delete(listener);
}

/** How test `test` of an execution ended, in this run and those before it, the latest last. */
export const testEnds = (execution: number, test: string): Promise<TestEnd[]> => call<TestEnd[]>("run/testEnds", { execution, test });

async function reload(): Promise<void> {
  const executions = await call<Execution[]>("run/executions").catch(() => []);
  const outputs: Record<number, Output> = {};
  const tests: Record<number, TestNode[]> = {};
  const unsteady: Record<number, string[]> = {};
  for (const execution of executions) {
    if (execution.tests) {
      const kept = await call<{ nodes: TestNode[]; unsteady: string[] }>("run/tests", { execution: execution.id }).catch(() => undefined);
      tests[execution.id] = kept?.nodes ?? [];
      unsteady[execution.id] = kept?.unsteady ?? [];
    }
    const kept = await call<{ chunks: { stream: Stream; text: string }[]; trimmed: boolean }>("run/output", {
      execution: execution.id,
    }).catch(() => undefined);
    let output = { ...EMPTY_OUTPUT, trimmed: kept?.trimmed ?? false };
    for (const chunk of kept?.chunks ?? []) output = append(output, chunk.stream, chunk.text);
    outputs[execution.id] = output;
  }
  useRun.setState((state) => {
    const notes = state.executions.filter((e) => e.note);
    for (const { id } of notes) outputs[id] = state.outputs[id] ?? EMPTY_OUTPUT;
    const all = [...notes, ...executions];
    return { executions: all, outputs, tests, unsteady, shown: all[all.length - 1]?.id ?? null };
  });
}

interface Chunk {
  execution: number;
  stream: Stream;
  text: string;
}

/** How often new output is drawn at most: a chatty process sends far more pieces than that. */
const OUTPUT_EVERY_MS = 33;
/** Output that came since it was last drawn, in order. */
let pending: Chunk[] = [];
let drawing: ReturnType<typeof setTimeout> | null = null;

function drawOutput(): void {
  drawing = null;
  const chunks = pending;
  pending = [];
  useRun.setState((state) => {
    const outputs = { ...state.outputs };
    for (const chunk of chunks) outputs[chunk.execution] = append(outputs[chunk.execution] ?? EMPTY_OUTPUT, chunk.stream, chunk.text);
    return { outputs };
  });
}

/** Adds `chunk` to what the next drawing shows, joined to the one before when it continues it. */
function queueOutput(chunk: Chunk): void {
  const last = pending[pending.length - 1];
  if (last && last.execution === chunk.execution && last.stream === chunk.stream) last.text += chunk.text;
  else pending.push({ ...chunk });
  drawing ??= setTimeout(drawOutput, OUTPUT_EVERY_MS);
}

/** The plugin that measures execution `id`, whose messages word what went wrong. */
function measurerOf(id: number): string | null {
  const { executions, types } = useRun.getState();
  const kind = executions.find((e) => e.id === id)?.type;
  return types.find((type) => type.id === kind)?.measurer ?? null;
}

/** Loads the words of the plugin whose failure ended `execution`, then draws it again with them. */
async function loadWords(execution: Execution): Promise<void> {
  const plugin = execution.error?.params?.plugin;
  const client = typeof plugin === "string" ? await core() : null;
  if (!client) return;
  await loadNamespaces(client, [plugin as string]);
  useRun.setState((state) => ({ executions: state.executions.map((e) => (e.id === execution.id ? { ...e } : e)) }));
}

/** Follows the window's executions and the menu's run commands. */
export async function connectRun(): Promise<void> {
  const client = await core();
  if (!client) return;
  try {
    const stored = localStorage.getItem(SELECTED_KEY());
    if (stored) useRun.setState({ selected: stored });
  } catch {
    // No storage: nothing was chosen before.
  }
  client.subscribe("run/execution", (params) => {
    const execution = params as Execution;
    const before = useRun.getState().executions.find((e) => e.id === execution.id);
    if (before) {
      useRun.setState((state) => {
        const looked = state.executions.find((e) => e.id === state.shown);
        // What it waited for has ended well: from its output on to the one that starts now.
        const goesOn = before.waiting && execution.state === "running" && looked?.name === before.waiting;
        return { executions: upsert(state.executions, execution), ...(goesOn ? { shown: execution.id } : {}) };
      });
    } else {
      adopt(execution);
    }
    void loadWords(execution).catch(() => {});
  });
  client.subscribe("run/output", (params) => queueOutput(params as Chunk));
  client.subscribe("run/test", (params) => {
    const { execution, node } = params as { execution: number; node: TestNode };
    useRun.setState((state) => ({ tests: { ...state.tests, [execution]: upsertNode(state.tests[execution] ?? [], node) } }));
  });
  client.subscribe("run/unsteady", (params) => {
    const { execution, tests } = params as { execution: number; tests: string[] };
    useRun.setState((state) => ({ unsteady: { ...state.unsteady, [execution]: tests } }));
  });
  client.subscribe("run/command", (params) => {
    const { command } = params as { command: string };
    if (command === "run") void runSelected();
    else if (command === "runFile") void runHere();
    else if (command === "debugFile") void runHere(true);
    else if (command === "debug") void runSelected(true);
    else if (command === "startOrResume") {
      if (currentSession()?.state === "stopped") void debugCommand("resume");
      else void runSelected(true);
    }
    else if (command === "build" || command === "rebuild" || command === "clean" || command === "check") void build(command);
    else if (command === "module") void buildModule();
    else if (command === "paste") setPasting(true);
    else if (command === "stop") void stopCurrent();
    else if (command === "edit") openConfigurations(useRun.getState().selected);
    else if (command === "toggleBreakpoint") {
      if (!activeCommands()?.run("toggleBreakpoint")) toast({ title: i18next.t("debug.noBreakpoints") });
    }
    else if (command === "resume" || command === "pause" || command === "stepOver" || command === "stepInto" || command === "stepOut") {
      void debugCommand(command);
    } else if (command === "reload") void reloadClasses();
  });
  await Promise.all([reload(), loadTypes(), loadConfigurations(), connectLinks(), connectCoverage(measurerOf), loadPastTests().catch((reason: unknown) => console.warn("run/pastTests", reason))]);
}
