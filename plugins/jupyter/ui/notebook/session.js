// A notebook that is open in this window, whichever tabs show it: its cells, its kernel, and
// what the kernel says. It outlives the component, which goes when the notebook's text is shown
// instead; what a cell prints meanwhile is written once the component is back.

import { append, change, insert, kernelOf, move, parse, print, randomId, remove, withKernel } from "./document.js";

/** How long what cells print is gathered before it is written. */
const GATHER_MS = 50;
/** How long the code rests before it is looked at, or the kernel before its variables are. */
const REST_MS = 400;
/** How much text one cell may print into the notebook. */
const MOST = 2_000_000;

const sessions = new Map();

class Session {
  constructor(sdk, file) {
    this.sdk = sdk;
    this.path = file.path;
    this.view = randomId();
    /** The tabs that show it; the first one's text is read and written. */
    this.files = [];
    this.notebook = null;
    /** `waiting` or `running`, by cell. */
    this.states = new Map();
    this.kernel = { state: "none", kernel: null, error: null };
    this.kernels = { list: null, chosen: null };
    this.installing = false;
    this.asks = null;
    /** What could not be done, as the plugin's code told it. */
    this.failure = null;
    this.news = [];
    this.timer = 0;
    this.runs = 0;
    /** Cells whose output goes once they show something new. */
    this.clearing = new Set();
    /** Cells that were not run, as the kernel did not start. */
    this.missed = [];
    /** What is wrong in the code, by cell. */
    this.problems = new Map();
    this.checked = "";
    this.checkTimer = 0;
    this.checking = false;
    /** What `variables` answered; undefined before, null when the kernel cannot tell. */
    this.variables = undefined;
    this.watching = 0;
    this.variablesTimer = 0;
    this.listeners = new Set();
    this.version = 0;
    this.stops = [
      sdk.backend.on("said", (news) => news.path === this.path && this.hear(news)),
      sdk.backend.on("kernel", (status) => status.path === this.path && this.hear({ kind: "kernel", status })),
      sdk.backend.on("installed", (done) => this.installed(done)),
      file.onClosed(() => this.close()),
    ];
    this.ask("open").then((status) => {
      if (!status) return;
      for (const cell of status.waiting) if (!this.states.has(cell)) this.states.set(cell, "waiting");
      const kept = status.kept.map((news) => ({ ...news, view: this.view }));
      this.news = [...kept, { kind: "kernel", status }, ...this.news];
      this.write();
    });
    // The page may still wait for the notebook's text.
    setTimeout(() => this.find(false));
  }

  /** Calls the plugin's code about this notebook; null when it failed, which is shown. */
  async ask(method, params = {}) {
    const about = this.notebook ? kernelOf(this.notebook) : {};
    try {
      return await this.sdk.backend.call(method, { path: this.path, view: this.view, ...about, ...params });
    } catch (failure) {
      this.failure = failure;
      this.tell();
      return null;
    }
  }

  tell() {
    this.version += 1;
    for (const listener of this.listeners) listener();
  }

  close() {
    sessions.delete(this.path);
    this.closed = true;
    clearTimeout(this.timer);
    clearTimeout(this.checkTimer);
    clearTimeout(this.variablesTimer);
    for (const stop of this.stops) stop();
    void this.sdk.backend.call("close", { path: this.path, view: this.view }).catch(() => {});
  }

  /** Shows it in one more tab; returns a stop. */
  attach(file) {
    this.files.push(file);
    if (this.files[0] === file) this.read();
    const stop = file.onText(() => {
      if (this.files[0] !== file) return;
      this.read();
      this.tell();
    });
    this.write();
    return () => {
      stop();
      const first = this.files[0] === file;
      this.files = this.files.filter((other) => other !== file);
      if (first && this.files[0]) this.read();
    };
  }

  read() {
    this.notebook = parse(this.files[0].text(), this.notebook);
    this.look();
  }

  /** The code cells, as the plugin's code takes them. */
  code() {
    return (this.notebook?.cells ?? []).filter((cell) => cell.type === "code").map((cell) => ({ cell: cell.key, code: cell.source }));
  }

  /** Has the code looked at for mistakes once it rests, when it is another than last time. */
  look() {
    clearTimeout(this.checkTimer);
    if (!this.closed) this.checkTimer = setTimeout(() => void this.check(), REST_MS);
  }

  async check() {
    // The code changed meanwhile is looked at after the answer.
    if (this.checking) return this.look();
    const cells = this.code();
    const now = JSON.stringify([cells, kernelOf(this.notebook ?? { metadata: {} }), this.kernels.chosen]);
    if (!this.notebook || now === this.checked) return;
    this.checked = now;
    this.checking = true;
    // Without an answer nothing is marked: the user did not ask for this.
    const found = await this.sdk.backend.call("check", { path: this.path, view: this.view, ...kernelOf(this.notebook), cells }).catch(() => null);
    this.checking = false;
    if (this.closed) return;
    // One typed in meanwhile keeps its marks, which move with the text, until the next look.
    const same = new Set(cells.filter(({ cell, code }) => this.cell(cell)?.source === code).map(({ cell }) => cell));
    const problems = new Map([...this.problems].filter(([cell]) => !same.has(cell) && this.cell(cell)));
    for (const { cell } of cells) {
      const own = (found ?? []).filter((one) => one.cell === cell);
      // Those a cell never had need no change.
      if (same.has(cell) && (own.length > 0 || this.problems.has(cell))) problems.set(cell, own);
    }
    this.problems = problems;
    this.tell();
  }

  /** Where what is at `offset` of the cell `key` is defined: a place in a cell or a file. */
  define(key, offset) {
    const cells = this.code();
    const at = cells.findIndex(({ cell }) => cell === key);
    return this.sdk.backend.call("define", { path: this.path, view: this.view, ...kernelOf(this.notebook), cells, at, offset });
  }

  /** Keeps `variables` up to date until the stop it returns is called. */
  watchVariables() {
    this.watching += 1;
    this.askVariables();
    return () => {
      this.watching -= 1;
    };
  }

  askVariables() {
    clearTimeout(this.variablesTimer);
    if (this.watching === 0 || this.closed) return;
    this.variablesTimer = setTimeout(async () => {
      if (this.states.size > 0 || this.kernel.state !== "idle") return;
      const told = await this.sdk.backend.call("variables", { path: this.path, view: this.view }).catch(() => null);
      // A cell that began meanwhile asks again when it is done.
      if (this.closed || this.states.size > 0) return;
      this.variables = told;
      this.tell();
    }, REST_MS / 2);
  }

  get readonly() {
    return this.files[0]?.readonly ?? true;
  }

  /** Makes `next` the notebook; edits with the same `group` in a row are undone together. */
  put(next, group) {
    if (next === this.notebook || this.readonly) return;
    this.notebook = next;
    this.files[0].setText(print(next), group);
    this.look();
    this.tell();
  }

  cell(key) {
    return this.notebook?.cells.find((cell) => cell.key === key) ?? null;
  }

  edit(key, source) {
    const cell = this.cell(key);
    if (cell && cell.source !== source) this.put(change(this.notebook, key, { source }), `edit:${key}`);
  }

  retype(key, type) {
    this.put(change(this.notebook, key, { type, outputs: [], count: null, displays: [] }));
  }

  /** Adds a cell after `key` (at the end without one) and returns its key. */
  add(key, type) {
    const { cells } = this.notebook;
    const at = cells.findIndex((cell) => cell.key === key);
    const [next, added] = insert(this.notebook, at < 0 ? cells.length : at + 1, type);
    this.put(next);
    return added;
  }

  remove(key) {
    this.put(remove(this.notebook, key));
  }

  move(key, steps) {
    this.put(move(this.notebook, key, steps));
  }

  clear() {
    let next = this.notebook;
    for (const cell of next.cells) {
      if (cell.type === "code" && (cell.outputs.length > 0 || cell.count !== null)) next = change(next, cell.key, { outputs: [], count: null, displays: [] });
    }
    this.put(next);
  }

  run(keys) {
    if (this.readonly) return;
    this.write();
    this.runs += 1;
    this.failure = null;
    this.missed = [];
    let next = this.notebook;
    const cells = [];
    for (const key of keys) {
      const cell = this.cell(key);
      if (cell?.type !== "code" || this.states.has(key)) continue;
      if (cell.outputs.length > 0 || cell.count !== null) next = change(next, key, { outputs: [], count: null, displays: [] });
      if (!cell.source.trim()) continue;
      cells.push({ cell: key, code: cell.source });
      this.states.set(key, "waiting");
    }
    this.put(next, `run:${this.runs}`);
    this.tell();
    if (cells.length === 0) return;
    void this.ask("run", { cells }).then((done) => {
      if (done !== null || !this.failure) return;
      for (const { cell } of cells) this.states.delete(cell);
      this.tell();
    });
  }

  answer(text) {
    const { cell, prompt, secret } = this.asks;
    this.asks = null;
    // As in a terminal, the question and the answer stay to be read.
    const output = { output_type: "stream", name: "stdout", text: `${prompt}${secret ? "········" : text}\n` };
    this.hear({ kind: "output", cell, output, view: this.view });
    void this.ask("answer", { text });
    this.tell();
  }

  async find(refresh) {
    const answer = await this.ask("kernels", { refresh });
    if (!answer) return;
    this.kernels = { list: answer.kernels, chosen: answer.chosen };
    this.look();
    this.tell();
  }

  choose(id) {
    const kernel = this.kernels.list?.find((other) => other.id === id);
    if (!kernel) return;
    this.kernels = { ...this.kernels, chosen: id };
    this.failure = null;
    this.put(withKernel(this.notebook, kernel));
    this.tell();
    void this.ask("choose", { id });
  }

  install(id) {
    this.installing = true;
    this.failure = null;
    this.tell();
    void this.ask("install", { id });
  }

  installed({ id, error }) {
    if (!this.installing) return;
    this.installing = false;
    this.failure = error;
    if (!error) {
      const own = this.kernel.kernel?.id === id;
      this.kernel = { ...this.kernel, state: "none", error: null };
      void this.find(false);
      if (own) this.run(this.missed);
    }
    this.tell();
  }

  hear(news) {
    this.news.push(news);
    if (!this.timer) this.timer = setTimeout(() => this.write(), GATHER_MS);
  }

  /** Writes what was heard into the notebook, once a tab shows it. */
  write() {
    clearTimeout(this.timer);
    this.timer = 0;
    if (!this.files[0] || !this.notebook || this.news.length === 0) return;
    const heard = this.news;
    this.news = [];
    const cells = new Map();
    const cell = (key) => cells.get(key) ?? this.cell(key);
    const set = (key, now) => {
      const before = cell(key);
      if (before) cells.set(key, { ...before, ...now });
    };
    let next = this.notebook;
    for (const news of heard) next = this.take(news, cell, set, next);
    for (const [key, { outputs, count, displays }] of cells) next = change(next, key, { outputs, count, displays });
    this.put(next, `run:${this.runs}`);
    this.tell();
  }

  take(news, cell, set, notebook) {
    const { kind, cell: key } = news;
    if (kind === "kernel") {
      const { state, kernel, error } = news.status;
      this.kernel = { state, kernel, error };
      if (["starting", "none", "gone", "failed"].includes(state)) this.variables = undefined;
      if (state === "idle") this.askVariables();
      if (kernel) this.kernels = { ...this.kernels, chosen: kernel.id };
      if (!["starting", "idle", "busy"].includes(state)) this.asks = null;
      // One of those a run in this window started.
      return kernel && this.runs > 0 && !kernelOf(notebook).spec ? withKernel(notebook, kernel) : notebook;
    }
    if (kind === "began") this.states.set(key, "running");
    if (kind === "done") {
      this.states.delete(key);
      this.askVariables();
      this.clearing.delete(key);
      if (this.asks?.cell === key) this.asks = null;
      if (news.status === "aborted") this.missed.push(key);
    }
    // Another window writes it, and this one sees it in the text.
    if (news.view !== this.view) return notebook;
    if (kind === "began") set(key, { count: news.count });
    if (kind === "asks") this.asks = news;
    if (kind === "cleared") {
      if (news.wait) this.clearing.add(key);
      else set(key, { outputs: [], displays: [] });
    }
    if (kind === "output") {
      if (this.clearing.delete(key)) set(key, { outputs: [], displays: [] });
      const now = cell(key);
      if (!now) return notebook;
      const printed = now.outputs.at(-1);
      if (news.output.output_type === "stream" && printed?.output_type === "stream" && printed.text.length > MOST) return notebook;
      const outputs = append(now.outputs, news.output);
      const displays = [...now.displays];
      if (news.display) displays[outputs.length - 1] = news.display;
      set(key, { outputs, displays });
    }
    if (kind === "changed") {
      for (const { key: of } of notebook.cells) {
        const { outputs, displays } = cell(of);
        if (!displays.includes(news.display)) continue;
        set(of, { outputs: outputs.map((output, i) => (displays[i] === news.display ? { ...output, ...news.output } : output)) });
      }
    }
    return notebook;
  }
}

/** The session of the notebook `file` shows. */
export function sessionOf(sdk, file) {
  let session = sessions.get(file.path);
  if (!session) {
    session = new Session(sdk, file);
    sessions.set(file.path, session);
  }
  return session;
}
