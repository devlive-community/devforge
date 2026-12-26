// The window's breakpoints and debug sessions: kept current from `debug/session`,
// `debug/threads` and `debug/breakpoints`, with the stopped program's threads, frames and
// variables asked for as the user looks at them.

import { toast } from "@devforge/ui";
import i18next from "i18next";
import { create } from "zustand";

import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { loadNamespaces } from "../i18n.ts";
import { openFile, sendTyping } from "../editor/store.ts";
import { openToolWindow } from "../workbench/openToolWindow.ts";

/** A breakpoint as the core lists it (crates/app/devforge-desktop/src/debugger.rs). */
export interface Breakpoint {
  line: number;
  enabled: boolean;
  condition?: string | null;
  logMessage?: string | null;
  verified?: boolean | null;
  actualLine?: number | null;
  message?: string | null;
}

/** What the user sets of a breakpoint. */
export type BreakpointSetting = Pick<Breakpoint, "line" | "enabled" | "condition" | "logMessage">;

export interface Stopped {
  reason: string;
  thread: number | null;
  allThreads: boolean;
  description?: string;
  text?: string;
}

export interface Session {
  id: number;
  name: string;
  state: "starting" | "running" | "stopped" | "terminated";
  stopped?: Stopped | null;
  exitCode?: number | null;
  /** Whether changed code can be put into the running program. */
  canReload?: boolean;
  /** Whether the program can stop when a field is used. */
  canWatch?: boolean;
}

/** The exception the program stopped at. */
export interface ExceptionInfo {
  id: string;
  description?: string;
  stack?: string;
}

/** The exceptions a debugger can stop at. */
export interface ExceptionFilters {
  /** The debugger's type, such as `java`. */
  type: string;
  /** The plugin whose messages word the titles. */
  plugin: string;
  filters: { id: string; title: string; enabled: boolean }[];
}

export interface Thread {
  id: number;
  name: string;
}

export interface Frame {
  id: number;
  name: string;
  path?: string;
  source?: string;
  line: number;
  column: number;
  hint?: string;
}

export interface Scope {
  name: string;
  reference: number;
  expensive: boolean;
}

export interface Variable {
  name: string;
  value: string;
  type?: string;
  reference: number;
  evaluateName?: string;
}

/** Children of a scope or variable: asked for once, when first opened. */
export type Children = { state: "loading" } | { state: "loaded"; variables: Variable[] } | { state: "failed"; error: string };

export type WatchAccess = "write" | "read" | "readWrite";

/** A field the program stops at when it is used. */
export interface Watch {
  id: string;
  description: string;
  access: WatchAccess;
  verified: boolean;
}

interface Evaluation {
  expression: string;
  result?: Variable;
  error?: string;
}

interface DebugStore {
  /** By file. */
  breakpoints: Record<string, Breakpoint[]>;
  exceptions: ExceptionFilters[];
  /** The session whose changed code is being reloaded. */
  reloading: number | null;
  sessions: Session[];
  /** The session the tool window shows. */
  current: number | null;
  threads: Thread[];
  thread: number | null;
  frames: Frame[];
  frame: number | null;
  scopes: Scope[];
  /** By variables reference. */
  children: Record<number, Children>;
  /** Open nodes of the variables tree, by their path of names. */
  open: Record<string, boolean>;
  evaluation: Evaluation | null;
  exception: ExceptionInfo | null;
  /** The fields watched, by session. */
  watches: Record<number, Watch[]>;
  /** Where the program stopped, for the editors: 1-based. */
  location: { path: string; line: number } | null;
}

const EMPTY_STOP = {
  threads: [],
  thread: null,
  frames: [],
  frame: null,
  scopes: [],
  children: {},
  open: {},
  evaluation: null,
  exception: null,
  location: null,
} satisfies Partial<DebugStore>;

export const useDebug = create<DebugStore>()(() => ({
  breakpoints: {},
  exceptions: [],
  reloading: null,
  sessions: [],
  current: null,
  watches: {},
  ...EMPTY_STOP,
}));

async function call<T>(method: string, params: unknown = null): Promise<T> {
  const client = await core();
  if (!client) throw new Error("no core");
  return client.request<T>(method, params);
}

/** Calls `method`, showing a failure as a toast. */
async function attempt<T>(method: string, params: unknown = null): Promise<T | undefined> {
  try {
    return await call<T>(method, params);
  } catch (reason) {
    toast({ title: errorText(reason), tone: "danger" });
    return undefined;
  }
}

// Breakpoints.

interface Listing {
  files: { path: string; breakpoints: Breakpoint[] }[];
}

function applyListing(listing: Listing): void {
  useDebug.setState({ breakpoints: Object.fromEntries(listing.files.map((f) => [f.path, f.breakpoints])) });
}

export async function loadBreakpoints(): Promise<void> {
  const listing = await call<Listing>("debug/breakpoints").catch(() => undefined);
  if (listing) applyListing(listing);
}

/** How long a file's breakpoints rest before they go to the core, so typing sends them once. */
const SEND_PAUSE_MS = 250;
/** The files whose breakpoints rest, and what sends them at once. */
const sending = new Map<string, { timer: ReturnType<typeof setTimeout>; send: () => Promise<void> }>();

/** Sets the breakpoints of `path`: shown at once, sent to the core after a pause. */
export function setFileBreakpoints(path: string, list: BreakpointSetting[]): void {
  const sorted = [...list].sort((a, b) => a.line - b.line);
  useDebug.setState((state) => ({ breakpoints: { ...state.breakpoints, [path]: sorted } }));
  clearTimeout(sending.get(path)?.timer);
  const send = async (): Promise<void> => {
    clearTimeout(sending.get(path)?.timer);
    sending.delete(path);
    const listing = await attempt<Listing>("debug/setBreakpoints", { path, breakpoints: sorted.map(setting) });
    // Newer changes are on their way: the answer would undo them for a moment.
    if (listing && !sending.has(path)) applyListing(listing);
  };
  sending.set(path, { timer: setTimeout(() => void send(), SEND_PAUSE_MS), send });
}

/** Sends the breakpoints that still rest, for a program about to start. */
export async function sendBreakpoints(): Promise<void> {
  await Promise.all([...sending.values()].map(({ send }) => send()));
}

function setting(b: Breakpoint): BreakpointSetting {
  return {
    line: b.line,
    enabled: b.enabled,
    ...(b.condition ? { condition: b.condition } : {}),
    ...(b.logMessage ? { logMessage: b.logMessage } : {}),
  };
}

/** Changes one breakpoint of `path`; `null` removes it. */
export function updateBreakpoint(path: string, line: number, change: Partial<BreakpointSetting> | null): void {
  const list = (useDebug.getState().breakpoints[path] ?? []).map(setting);
  const next = change === null ? list.filter((b) => b.line !== line) : list.map((b) => (b.line === line ? { ...b, ...change } : b));
  setFileBreakpoints(path, next);
}

export function removeAllBreakpoints(): void {
  for (const path of Object.keys(useDebug.getState().breakpoints)) setFileBreakpoints(path, []);
}

// Exceptions.

export async function loadExceptions(): Promise<void> {
  const client = await core();
  const exceptions = await call<ExceptionFilters[]>("debug/exceptions").catch(() => undefined);
  if (client && exceptions) {
    await loadNamespaces(client, exceptions.map((e) => e.plugin)).catch(() => {});
    useDebug.setState({ exceptions });
  }
}

/** Stops, or no longer stops, the programs debugger `type` debugs at the exceptions `id` names. */
export async function stopAtExceptions(type: string, id: string, enabled: boolean): Promise<void> {
  const before = useDebug.getState().exceptions;
  const exceptions = before.map((e) => (e.type === type ? { ...e, filters: e.filters.map((f) => (f.id === id ? { ...f, enabled } : f)) } : e));
  useDebug.setState({ exceptions });
  const filters = exceptions.find((e) => e.type === type)?.filters.filter((f) => f.enabled) ?? [];
  const kept = await attempt<ExceptionFilters[]>("debug/setExceptions", { type, filters: filters.map((f) => f.id) });
  if (kept === undefined) await loadExceptions();
}

// Sessions.

export function currentSession(): Session | undefined {
  const { sessions, current } = useDebug.getState();
  return sessions.find((s) => s.id === current);
}

/** Shows the debug tool window in its panel. */
function revealDebugger(): void {
  openToolWindow((w) => w.builtin === "debug");
}

function takeSession(session: Session): void {
  const previous = useDebug.getState().sessions.find((s) => s.id === session.id);
  useDebug.setState((state) => {
    const others = state.sessions.filter((s) => s.id !== session.id);
    const sessions = session.state === "terminated" ? others : [...others, session].sort((a, b) => a.id - b.id);
    const current =
      session.state === "terminated"
        ? state.current === session.id
          ? (others.at(-1)?.id ?? null)
          : state.current
        : (state.current ?? session.id);
    const left = state.current === session.id && session.state !== "stopped";
    return { sessions, current, ...(left ? EMPTY_STOP : {}) };
  });
  if (session.state === "stopped" && (previous?.state !== "stopped" || previous.stopped?.thread !== session.stopped?.thread)) {
    useDebug.setState({ current: session.id });
    revealDebugger();
    void showStop(session);
  }
}

/** Looks at where `session` stopped: its threads, the stopped thread's stack and top frame. */
async function showStop(session: Session): Promise<void> {
  const threads = (await attempt<Thread[]>("debug/threads", { session: session.id })) ?? [];
  if (useDebug.getState().current !== session.id) return;
  const thread = session.stopped?.thread ?? threads[0]?.id ?? null;
  useDebug.setState({ threads, thread, exception: null });
  if (session.stopped?.reason === "exception" && thread !== null) {
    void call<ExceptionInfo | null>("debug/exception", { session: session.id, thread }).then(
      (exception) => useDebug.getState().current === session.id && currentSession()?.state === "stopped" && useDebug.setState({ exception }),
      () => {},
    );
  }
  if (thread !== null) await selectThread(thread);
}

export async function selectThread(thread: number): Promise<void> {
  const session = currentSession();
  if (!session) return;
  useDebug.setState({ thread, frames: [], frame: null, scopes: [], children: {}, open: {} });
  const frames = (await attempt<Frame[]>("debug/stack", { session: session.id, thread })) ?? [];
  if (useDebug.getState().thread !== thread) return;
  useDebug.setState({ frames });
  const top = frames.find((f) => f.path && f.hint !== "subtle") ?? frames[0];
  if (top) await selectFrame(top.id);
}

export async function selectFrame(id: number): Promise<void> {
  const session = currentSession();
  const frame = useDebug.getState().frames.find((f) => f.id === id);
  if (!session || !frame) return;
  const location = frame.path ? { path: frame.path, line: frame.line } : null;
  useDebug.setState({ frame: id, scopes: [], children: {}, open: {}, location });
  if (location) void openFile(location.path, { reveal: { line: Math.max(location.line - 1, 0), from: 0, to: 0 } });
  const scopes = (await attempt<Scope[]>("debug/scopes", { session: session.id, frame: id })) ?? [];
  if (useDebug.getState().frame !== id) return;
  useDebug.setState({ scopes });
  // The cheap scopes open at once, as the user wants to see them first.
  for (const scope of scopes) {
    if (!scope.expensive) void toggleNode(scope.name, scope.reference);
  }
}

/** Opens or closes a node of the variables tree, asking for its children the first time. */
export async function toggleNode(key: string, reference: number): Promise<void> {
  const state = useDebug.getState();
  const opening = !state.open[key];
  useDebug.setState({ open: { ...state.open, [key]: opening } });
  if (!opening || reference === 0 || state.children[reference]) return;
  const session = currentSession();
  if (!session) return;
  useDebug.setState((s) => ({ children: { ...s.children, [reference]: { state: "loading" } } }));
  try {
    const variables = await call<Variable[]>("debug/variables", { session: session.id, reference });
    useDebug.setState((s) => ({ children: { ...s.children, [reference]: { state: "loaded", variables } } }));
  } catch (reason) {
    useDebug.setState((s) => ({ children: { ...s.children, [reference]: { state: "failed", error: errorText(reason) } } }));
  }
}

function keepWatches(session: number, watches: Watch[] | undefined): void {
  if (watches) useDebug.setState((state) => ({ watches: { ...state.watches, [session]: watches } }));
}

/** Stops the program when `name`, in the variable `reference`, is used as `access` says. */
export async function watchField(reference: number, name: string, access: WatchAccess): Promise<void> {
  const session = currentSession();
  if (!session) return;
  const watches = await attempt<Watch[]>("debug/watch", { session: session.id, reference, name, access });
  keepWatches(session.id, watches);
  const watch = watches?.at(-1);
  if (!watch) return;
  if (watch.verified) toast({ title: i18next.t("debug.watches.added", { field: watch.description }), tone: "success" });
  else toast({ title: i18next.t("debug.watches.refused", { field: watch.description }), tone: "warning" });
}

export async function unwatchField(id: string): Promise<void> {
  const session = currentSession();
  if (session) keepWatches(session.id, await attempt<Watch[]>("debug/unwatch", { session: session.id, id }));
}

export async function evaluate(expression: string): Promise<void> {
  const session = currentSession();
  if (!session || !expression.trim()) return;
  const { frame } = useDebug.getState();
  useDebug.setState({ evaluation: { expression } });
  try {
    const result = await call<Variable>("debug/evaluate", {
      session: session.id,
      expression,
      frame,
      context: "watch",
    });
    useDebug.setState({ evaluation: { expression, result } });
  } catch (reason) {
    useDebug.setState({ evaluation: { expression, error: errorText(reason) } });
  }
}

export function selectSession(id: number): void {
  useDebug.setState({ current: id, ...EMPTY_STOP });
  const session = useDebug.getState().sessions.find((s) => s.id === id);
  if (session?.state === "stopped") void showStop(session);
}

/** The thread the stepping commands act on. */
function actingThread(session: Session): number | null {
  return useDebug.getState().thread ?? session.stopped?.thread ?? null;
}

export type Command = "resume" | "pause" | "stepOver" | "stepInto" | "stepOut";

/** Carries out a stepping command on the current session, when it applies. */
export async function command(name: Command): Promise<void> {
  const session = currentSession();
  if (!session) {
    toast({ title: i18next.t("debug.none") });
    return;
  }
  const stopped = session.state === "stopped";
  if (name === "pause") {
    if (session.state !== "running") return;
    const thread = useDebug.getState().thread ?? 0;
    await attempt("debug/pause", { session: session.id, thread });
    return;
  }
  const thread = actingThread(session);
  if (!stopped || thread === null) return;
  // Running until it says otherwise, so its next stop shows even if it comes before the
  // core says it runs.
  useDebug.setState((state) => ({
    ...EMPTY_STOP,
    sessions: state.sessions.map((s) => (s.id === session.id ? { ...s, state: "running", stopped: null } : s)),
  }));
  if (name === "resume") await attempt("debug/resume", { session: session.id, thread });
  else {
    const step = name === "stepOver" ? "over" : name === "stepInto" ? "into" : "out";
    await attempt("debug/step", { session: session.id, thread, step });
  }
}

/** Puts the project's changed code into the program that is debugged. */
export async function reloadClasses(): Promise<void> {
  const session = currentSession();
  if (!session?.canReload) {
    toast({ title: i18next.t(session ? "errors.debug.reload.unsupported" : "debug.none") });
    return;
  }
  if (useDebug.getState().reloading !== null) return;
  useDebug.setState({ reloading: session.id });
  try {
    await sendTyping();
    const { classes } = await call<{ classes: string[] }>("debug/reload", { session: session.id });
    toast(
      classes.length > 0
        ? { title: i18next.t("debug.reload.done"), tone: "success" }
        : { title: i18next.t("debug.reload.nothing") },
    );
    // The stopped thread's frames may have been left and entered again.
    const now = currentSession();
    if (now?.id === session.id && now.state === "stopped") void showStop(now);
  } catch (reason) {
    toast({ title: i18next.t("debug.reload.failed"), description: errorText(reason), tone: "danger" });
  } finally {
    useDebug.setState({ reloading: null });
  }
}

/** Follows the window's breakpoints and debug sessions. */
export async function connectDebug(): Promise<void> {
  const client = await core();
  if (!client) return;
  client.subscribe("debug/session", (params) => takeSession(params as Session));
  client.subscribe("debug/breakpoints", () => void loadBreakpoints());
  client.subscribe("plugins/changed", () => void loadExceptions());
  client.subscribe("debug/threads", (params) => {
    const { session } = params as { session: number };
    if (useDebug.getState().current !== session) return;
    void call<Thread[]>("debug/threads", { session }).then(
      (threads) => useDebug.getState().current === session && useDebug.setState({ threads }),
      () => {},
    );
  });
  const sessions = await call<Session[]>("debug/sessions").catch(() => []);
  for (const session of sessions) takeSession(session);
  await Promise.all([loadBreakpoints(), loadExceptions()]);
}
