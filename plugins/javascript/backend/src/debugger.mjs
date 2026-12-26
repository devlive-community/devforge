// The debug adapter for Node.js: the Debug Adapter Protocol on stdin and stdout, the inspector
// of the program on the port it is told to attach to.
import { readFileSync, realpathSync } from "node:fs";
import { basename, dirname, isAbsolute, relative, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const THREAD = 1;
let sequence = 0;
function send(message) {
  const text = JSON.stringify({ seq: ++sequence, ...message });
  process.stdout.write(`Content-Length: ${Buffer.byteLength(text)}\r\n\r\n${text}`);
}
const event = (name, body) => send({ type: "event", event: name, body });

// ---- The inspector ----

let socket;
let asked = 0;
const waiting = new Map();
let over = false;

function inspect(method, params) {
  return new Promise((done, fail) => {
    if (socket?.readyState !== 1) return fail(new Error("The program has ended."));
    const id = ++asked;
    waiting.set(id, { done, fail });
    socket.send(JSON.stringify({ id, method, params }));
  });
}

function end() {
  if (over) return;
  over = true;
  for (const { fail } of waiting.values()) fail(new Error("The program has ended."));
  waiting.clear();
  event("terminated", {});
}

async function connect(port) {
  if (typeof WebSocket === "undefined") throw new Error("Debugging needs Node.js 22 or later.");
  const answer = await fetch(`http://127.0.0.1:${port}/json/list`);
  const [target] = await answer.json();
  socket = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((done, fail) => {
    socket.onopen = done;
    socket.onerror = () => fail(new Error("The program's inspector cannot be reached."));
  });
  socket.onerror = null;
  socket.onclose = end;
  socket.onmessage = ({ data }) => {
    const message = JSON.parse(data);
    if (message.id === undefined) return void on[message.method]?.(message.params);
    const { done, fail } = waiting.get(message.id) ?? {};
    waiting.delete(message.id);
    if (message.error) fail?.(new Error(message.error.message));
    else done?.(message.result);
  };
}

// ---- Files ----

// The IDE knows files by the project's path, which may lead through links Node.js resolves.
let root = process.cwd();
let real = root;
const realOf = (path) => {
  try {
    return realpathSync.native(path);
  } catch {
    return path;
  }
};
function known(path) {
  const inner = relative(real, path);
  return inner.startsWith("..") ? path : resolve(root, inner);
}

/** Of each script: its address, file, and source map once read. */
const scripts = new Map();

const DIGITS = new Map([..."ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"].map((c, i) => [c, i]));

/** The mappings of a source map: `{line, column, source, from: {line, column}}`, from 0, in order. */
function mappings(map) {
  const found = [];
  let [source, line, column] = [0, 0, 0];
  map.mappings.split(";").forEach((text, at) => {
    let generated = 0;
    for (const segment of text.split(",")) {
      const numbers = [];
      let [value, shift] = [0, 0];
      for (const c of segment) {
        const digit = DIGITS.get(c);
        value += (digit & 31) << shift;
        if (digit & 32) shift += 5;
        else {
          numbers.push(value & 1 ? -(value >> 1) : value >> 1);
          [value, shift] = [0, 0];
        }
      }
      if (numbers.length === 0) continue;
      generated += numbers[0];
      if (numbers.length < 4) continue;
      source += numbers[1];
      line += numbers[2];
      column += numbers[3];
      found.push({ line: at, column: generated, source, from: { line, column } });
    }
  });
  return found;
}

function readMap(script) {
  if (!script.mapUrl || script.map !== undefined) return script.map;
  script.map = null;
  try {
    const inline = /^data:[^,]*?(;base64)?,(.*)$/s.exec(script.mapUrl);
    const base = script.file ? dirname(script.file) : real;
    const text = inline ? (inline[1] ? Buffer.from(inline[2], "base64").toString() : decodeURIComponent(inline[2])) : readFileSync(resolve(base, decodeURIComponent(script.mapUrl)), "utf8");
    const map = JSON.parse(text);
    const from = resolve(base, inline ? "." : dirname(script.mapUrl), map.sourceRoot ?? "");
    const sources = map.sources.map((s) => realOf(s?.startsWith("file:") ? fileURLToPath(s) : resolve(from, s ?? "")));
    script.map = { sources, list: mappings(map) };
  } catch {
    // Without its map the script is shown as it runs.
  }
  return script.map;
}

/** Where a place of a script (from 0) is written: a file with a line and column from 1. */
function written({ scriptId, lineNumber, columnNumber = 0 }) {
  const script = scripts.get(scriptId);
  const map = script && readMap(script);
  if (map) {
    let best;
    for (const m of map.list) {
      if (m.line > lineNumber || (m.line === lineNumber && m.column > columnNumber)) break;
      if (m.line === lineNumber) best = m;
    }
    if (best) return { path: map.sources[best.source], line: best.from.line + 1, column: best.from.column + 1 };
  }
  return { path: script?.file, name: script?.url, line: lineNumber + 1, column: columnNumber + 1 };
}

// ---- Breakpoints ----

/** By file: what the IDE asked for, `{id, line, condition, logMessage, set: [inspector ids]}`. */
const breakpoints = new Map();
const owners = new Map();
let lastBreakpoint = 0;

const literal = (text) => text.replace(/[\\^$.*+?()[\]{}|/]/g, "\\$&");
/** Fits a file's address however its signs are escaped: Node.js itself writes `~` both as it is and as `%7E`. */
const address = (path) =>
  [...decodeURIComponent(pathToFileURL(path).href)]
    .map((sign) => {
      if (/[\w/:.-]/.test(sign)) return literal(sign);
      const escaped = [...Buffer.from(sign)].map((byte) => `%${byte.toString(16).toUpperCase().padStart(2, "0")}`).join("");
      return `(?:${literal(sign)}|${escaped})`;
    })
    .join("");

function conditionOf({ condition, logMessage }) {
  if (!logMessage) return condition || undefined;
  const text = logMessage.split(/\{([^{}]*)\}/).map((part, i) => (i % 2 ? `(${part})` : JSON.stringify(part)));
  const log = `(console.log([${text.join(",")}].map((v) => typeof v === "string" ? v : typeof v === "object" ? JSON.stringify(v) : String(v)).join("")), false)`;
  return condition ? `(${condition}) && ${log}` : log;
}

function resolved(breakpoint, location) {
  const place = written(location);
  Object.assign(breakpoint, { verified: true, line: place.line });
}
const told = ({ id, verified = false, line }) => ({ id, verified, line });

/** Sets a breakpoint in a script made from the file, by its source map. */
async function setMapped(path, breakpoint, scriptId, script) {
  const source = readMap(script)?.sources.indexOf(path) ?? -1;
  if (source < 0) return;
  const lines = script.map.list.filter((m) => m.source === source && m.from.line >= breakpoint.asked - 1);
  if (lines.length === 0) return;
  const line = Math.min(...lines.map((m) => m.from.line));
  const first = lines.filter((m) => m.from.line === line).reduce((a, b) => (b.line < a.line || (b.line === a.line && b.column < a.column) ? b : a));
  const answer = await inspect("Debugger.setBreakpoint", {
    location: { scriptId, lineNumber: first.line, columnNumber: first.column },
    condition: conditionOf(breakpoint),
  });
  breakpoint.set.push(answer.breakpointId);
  owners.set(answer.breakpointId, breakpoint);
  resolved(breakpoint, answer.actualLocation);
}

async function setBreakpoints({ source, breakpoints: wanted = [] }) {
  const path = realOf(source.path);
  for (const old of breakpoints.get(path) ?? []) {
    for (const id of old.set) {
      owners.delete(id);
      await inspect("Debugger.removeBreakpoint", { breakpointId: id });
    }
  }
  const list = wanted.map(({ line, condition, logMessage }) => ({ id: ++lastBreakpoint, line, asked: line, condition, logMessage, set: [] }));
  breakpoints.set(path, list);
  for (const breakpoint of list) {
    try {
      // A script with a source map has other lines than its file.
      const mapped = [...scripts].filter(([, s]) => readMap(s)?.sources.includes(path));
      for (const [id, script] of mapped) await setMapped(path, breakpoint, id, script);
      if (mapped.length > 0) continue;
      const answer = await inspect("Debugger.setBreakpointByUrl", {
        // Jest runs files under their path, Node.js under their address, which may lead through
        // a link or, on Windows, have a folder's short name.
        urlRegex: `^(?:${[...new Set([path, source.path])].flatMap((p) => [address(p), literal(p)]).join("|")})$`,
        lineNumber: breakpoint.asked - 1,
        condition: conditionOf(breakpoint),
      });
      breakpoint.set.push(answer.breakpointId);
      owners.set(answer.breakpointId, breakpoint);
      if (answer.locations[0]) resolved(breakpoint, answer.locations[0]);
    } catch {
      // It stays unverified.
    }
  }
  return { breakpoints: list.map(told) };
}

/** Before a script with a source map runs: moves the breakpoints of its files into it. */
async function moveBreakpoints(scriptId) {
  const script = scripts.get(scriptId);
  for (const path of readMap(script)?.sources ?? []) {
    for (const breakpoint of breakpoints.get(path) ?? []) {
      if (path === script.file) {
        for (const id of breakpoint.set.splice(0)) {
          owners.delete(id);
          await inspect("Debugger.removeBreakpoint", { breakpointId: id });
        }
      }
      await setMapped(path, breakpoint, scriptId, script).catch(() => {});
      event("breakpoint", { reason: "changed", breakpoint: told(breakpoint) });
    }
  }
}

// ---- Where the program is stopped ----

let paused;
let started = false;
/** What the IDE may look into while the program is stopped, by reference. */
let handles = [];
const handle = (value) => handles.push(value);

function forget() {
  paused = undefined;
  handles = [];
}

async function stopped(params) {
  if (params.reason === "instrumentation" || params.data?.scriptId) {
    await moveBreakpoints(params.data?.scriptId ?? params.callFrames[0].location.scriptId);
    if (!params.hitBreakpoints?.some((id) => owners.has(id))) return inspect("Debugger.resume");
  }
  const hit = params.hitBreakpoints?.some((id) => owners.has(id));
  // The program waits at its first line for the debugger, not for the user.
  if (!started && !hit) {
    started = true;
    return inspect("Debugger.resume");
  }
  started = true;
  paused = params;
  const thrown = params.reason === "exception" || params.reason === "promiseRejection";
  const reason = hit ? "breakpoint" : thrown ? "exception" : pausing ? "pause" : "step";
  pausing = false;
  event("stopped", {
    reason,
    threadId: THREAD,
    allThreadsStopped: true,
    ...(thrown ? { text: params.data?.description?.split("\n")[0] ?? shown(params.data ?? {}) } : {}),
  });
}
let pausing = false;

const on = {
  "Debugger.scriptParsed": ({ scriptId, url, sourceMapURL }) => {
    const file = url.startsWith("file:") ? fileURLToPath(url) : isAbsolute(url) ? url : undefined;
    scripts.set(scriptId, { url, file: file && realOf(file), mapUrl: sourceMapURL });
  },
  "Debugger.breakpointResolved": ({ breakpointId, location }) => {
    const breakpoint = owners.get(breakpointId);
    if (!breakpoint) return;
    resolved(breakpoint, location);
    event("breakpoint", { reason: "changed", breakpoint: told(breakpoint) });
  },
  "Debugger.paused": (params) => void stopped(params).catch(() => {}),
  "Debugger.resumed": () => {
    if (!paused) return;
    forget();
    event("continued", { threadId: THREAD, allThreadsContinued: true });
  },
  // It ran to its end and waits for the debugger to go.
  "NodeRuntime.waitingForDisconnect": () => socket.close(),
};

// ---- Values ----

function shown(value) {
  if (value.type === "string") return JSON.stringify(value.value);
  if (value.type === "undefined") return "undefined";
  if (value.unserializableValue) return value.unserializableValue;
  if (value.subtype === "null") return "null";
  if (value.type === "function") return `ƒ ${/^(?:async\s+)?(?:function\s*\*?\s*)?([\w$]*)/.exec(value.description ?? "")?.[1] ?? ""}()`;
  const { preview } = value;
  if (preview && ["array", undefined].includes(value.subtype)) {
    const part = (p) => (p.type === "string" ? JSON.stringify(p.value) : p.type === "function" ? "ƒ" : (p.value ?? p.type));
    const list = preview.properties.map((p) => (value.subtype === "array" ? part(p) : `${p.name}: ${part(p)}`));
    if (preview.overflow) list.push("…");
    if (value.subtype === "array") return `(${/\((\d+)\)/.exec(value.description)?.[1] ?? list.length}) [${list.join(", ")}]`;
    return `${value.className === "Object" ? "" : `${value.className} `}{${list.join(", ")}}`;
  }
  return value.description ?? String(value.value);
}
const typeOf = (value) => (value.type === "object" ? (value.className ?? value.subtype ?? "object") : value.type);
const told1 = (value) => ({ type: typeOf(value), variablesReference: value.objectId ? handle({ object: value.objectId }) : 0 });

function variable(name, value, parent) {
  const plain = /^[A-Za-z_$][\w$]*$/.test(name);
  const path = parent === undefined ? name : plain ? `${parent}.${name}` : `${parent}[${/^\d+$/.test(name) ? name : JSON.stringify(name)}]`;
  const reference = value.objectId ? handle({ object: value.objectId, path }) : 0;
  return { name, value: shown(value), type: typeOf(value), variablesReference: reference, evaluateName: path };
}

async function variables({ variablesReference }) {
  const { object, path, extra = [] } = handles[variablesReference - 1] ?? {};
  if (!object) return { variables: [] };
  const answer = await inspect("Runtime.getProperties", { objectId: object, ownProperties: true, generatePreview: true });
  const list = extra.map(([name, value]) => variable(name, value));
  for (const { name, value, get } of answer.result) {
    if (value) list.push(variable(name, value, path));
    else if (get?.objectId) list.push({ name, value: "(…)", type: "getter", variablesReference: 0, evaluateName: path && `${path}.${name}` });
  }
  for (const { name, value } of answer.internalProperties ?? []) {
    if (name === "[[Entries]]" && value) list.push({ ...variable(name, value), evaluateName: undefined });
  }
  return { variables: list };
}

const frameAt = (id) => paused?.callFrames[id - 1];

// ---- Requests ----

let exceptions = "none";
const STEPS = { next: "stepOver", stepIn: "stepInto", stepOut: "stepOut", continue: "resume" };
const requests = {
  initialize: () => ({
    supportsConfigurationDoneRequest: true,
    supportsConditionalBreakpoints: true,
    supportsLogPoints: true,
    supportsEvaluateForHovers: true,
    supportsExceptionInfoRequest: true,
    supportsTerminateRequest: true,
    exceptionBreakpointFilters: [
      { filter: "all", label: "All", default: false },
      { filter: "uncaught", label: "Uncaught", default: true },
    ],
  }),
  async attach(args) {
    if (args.root) [root, real] = [args.root, realOf(args.root)];
    await connect(args.port);
    await inspect("NodeRuntime.notifyWhenWaitingForDisconnect", { enabled: true }).catch(() => {});
    await inspect("Runtime.enable");
    await inspect("Debugger.enable");
    await inspect("Debugger.setAsyncCallStackDepth", { maxDepth: 8 });
    await inspect("Debugger.setBlackboxPatterns", { patterns: ["^node:"] });
    await inspect("Debugger.setInstrumentationBreakpoint", { instrumentation: "beforeScriptWithSourceMapExecution" });
    setImmediate(() => event("initialized"));
  },
  setBreakpoints,
  async setExceptionBreakpoints({ filters = [] }) {
    exceptions = filters.includes("all") ? "all" : filters.includes("uncaught") ? "uncaught" : "none";
    await inspect("Debugger.setPauseOnExceptions", { state: exceptions });
  },
  async configurationDone() {
    await inspect("Runtime.runIfWaitingForDebugger");
  },
  threads: () => ({ threads: [{ id: THREAD, name: "main" }] }),
  stackTrace({ startFrame = 0, levels }) {
    const frames = (paused?.callFrames ?? []).map((frame, i) => {
      const place = written(frame.location);
      const inner = !place.path;
      return {
        id: i + 1,
        name: frame.functionName || "(anonymous)",
        source: inner ? { name: place.name } : { name: basename(place.path), path: known(place.path) },
        line: place.line,
        column: place.column,
        ...(inner ? { presentationHint: "subtle" } : {}),
      };
    });
    const end = levels ? startFrame + levels : undefined;
    return { stackFrames: frames.slice(startFrame, end), totalFrames: frames.length };
  },
  scopes({ frameId }) {
    const frame = frameAt(frameId);
    const NAMES = { local: "Local", closure: "Closure", block: "Block", catch: "Catch", module: "Module", script: "Script", global: "Global", with: "With", eval: "Eval" };
    const scopes = (frame?.scopeChain ?? []).map((scope, i) => {
      const extra = i === 0 && frame.this && frame.this.type !== "undefined" ? [["this", frame.this]] : [];
      if (i === 0 && frame.returnValue) extra.unshift(["(return value)", frame.returnValue]);
      return { name: NAMES[scope.type] ?? scope.type, variablesReference: handle({ object: scope.object.objectId, extra }), expensive: scope.type === "global" };
    });
    return { scopes };
  },
  variables,
  async evaluate({ expression, frameId, context }) {
    const quiet = context === "hover" || context === "watch";
    const params = { expression, generatePreview: true, silent: true, throwOnSideEffect: context === "hover", replMode: !quiet };
    const frame = frameAt(frameId);
    const { replMode, ...inFrame } = params;
    const answer = frame
      ? await inspect("Debugger.evaluateOnCallFrame", { ...inFrame, callFrameId: frame.callFrameId })
      : await inspect("Runtime.evaluate", { ...params, replMode });
    if (answer.exceptionDetails) {
      const { exception, text } = answer.exceptionDetails;
      throw new Error(exception?.description?.split("\n")[0] ?? (exception ? shown(exception) : text));
    }
    return { result: shown(answer.result), ...told1(answer.result) };
  },
  exceptionInfo() {
    const data = paused?.data ?? {};
    const [first, ...rest] = (data.description ?? shown(data)).split("\n");
    const [, id, text] = /^([\w$.]+)(?: \[[^\]]*\])?: (.*)$/.exec(first) ?? [undefined, data.className ?? data.type ?? "Error", first];
    return { exceptionId: id, description: text, breakMode: data.uncaught ? "unhandled" : "always", details: { message: text, stackTrace: rest.length ? [first, ...rest].join("\n") : "" } };
  },
  async pause() {
    pausing = true;
    await inspect("Debugger.pause");
  },
  async terminate() {
    await inspect("Runtime.evaluate", { expression: "process.exit(130)", silent: true }).catch(() => {});
  },
  async disconnect() {
    setImmediate(() => {
      socket?.close();
      setTimeout(() => process.exit(0), 50);
    });
  },
};
for (const [name, method] of Object.entries(STEPS)) {
  requests[name] = async () => {
    await inspect(`Debugger.${method}`);
    return name === "continue" ? { allThreadsContinued: true } : {};
  };
}

async function handleRequest({ seq, command, arguments: args }) {
  const answer = { type: "response", request_seq: seq, command };
  try {
    if (!requests[command]) throw new Error(`Unknown request ${command}`);
    send({ ...answer, success: true, body: (await requests[command](args ?? {})) ?? {} });
  } catch (error) {
    send({ ...answer, success: false, message: error.message, body: { error: { id: 1, format: error.message } } });
  }
}

let buffer = Buffer.alloc(0);
let queue = Promise.resolve();
process.stdin.on("data", (data) => {
  buffer = Buffer.concat([buffer, data]);
  for (;;) {
    const at = buffer.indexOf("\r\n\r\n");
    if (at < 0) return;
    const length = Number(/Content-Length: *(\d+)/i.exec(buffer.subarray(0, at).toString())?.[1]);
    if (buffer.length < at + 4 + length) return;
    const message = JSON.parse(buffer.subarray(at + 4, at + 4 + length).toString());
    buffer = buffer.subarray(at + 4 + length);
    // One after the other: breakpoints are set before the program goes on.
    if (message.type === "request") queue = queue.then(() => handleRequest(message));
  }
});
process.stdin.on("end", () => process.exit(0));
