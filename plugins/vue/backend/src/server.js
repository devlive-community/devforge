// A language server for Vue components, which the JavaScript plugin starts with Node.js:
// `node <this> <folder of vue-tsc>` in the project's folder. Vue's compiler makes TypeScript of a component, script and
// template alike, and TypeScript answers about it; both are the ones the project installed.
const fs = require("node:fs");
const path = require("node:path");
const { createRequire } = require("node:module");
const { fileURLToPath, pathToFileURL } = require("node:url");

const output = process.stdout.write.bind(process.stdout);
// What the project's code prints is not part of the protocol.
process.stdout.write = process.stderr.write.bind(process.stderr);

const installed = process.argv[2];
// Its own packages lie beside it where it really is, such as in pnpm's store.
const checker = createRequire(path.join(fs.realpathSync(installed), "package.json"));
const vue = checker("@vue/language-core");
const { createLanguage, FileMap } = createRequire(checker.resolve("@volar/typescript/package.json"))("@volar/language-core");
const { createProxyLanguageService } = checker("@volar/typescript/lib/node/proxyLanguageService");
const { decorateLanguageServiceHost } = checker("@volar/typescript/lib/node/decorateLanguageServiceHost");
const { resolveFileLanguageId } = checker("@volar/typescript/lib/common");
const ts = typescript();

/** The project's TypeScript, when it can be asked from JavaScript, or the one beside the checker. */
function typescript() {
  for (const from of [createRequire(path.join(installed, "../../package.json")), checker]) {
    try {
      const found = from("typescript");
      if (found.createLanguageService) return found;
    } catch {
      // Not installed there.
    }
  }
  throw new Error("The project has no TypeScript that Vue's tools work with");
}

const slashes = (file) => file.replace(/\\/g, "/");
const fileOf = (uri) => slashes(fileURLToPath(uri));
const uriOf = (file) => pathToFileURL(file).href;

/** The open components by path: `{ uri, version, text, stamp }`. */
const open = new Map();
let stamps = 0;
/** Counts what may have changed on the disk; files are looked at again when it did. */
let epoch = 0;
let looked = 0;

/** Files on the disk change without a word: they are looked at again after a while. */
function look() {
  if (Date.now() - looked < 1000) return;
  looked = Date.now();
  epoch++;
}

// Projects

class Project {
  constructor(folder, config) {
    this.config = config;
    this.written = config && stampOf(config);
    const parsed = config ? vue.createParsedCommandLine(ts, ts.sys, config) : vue.createParsedCommandLineByJson(ts, ts.sys, slashes(folder), {});
    this.files = new Set(config ? filesOf(config, vue.getAllExtensions(parsed.vueOptions)) : []);
    this.references = (parsed.projectReferences ?? []).map((reference) => slashes(ts.resolveProjectReferencePath(reference)));
    const options = { ...parsed.options, allowNonTsExtensions: true, noEmit: true, composite: false, incremental: false, declaration: false };
    // A project without a configuration is JavaScript, most likely.
    if (!config) options.allowJs = true;
    const seen = new Map();
    const versionOf = (file) => {
      const known = open.get(file);
      if (known) return `open${known.stamp}`;
      const entry = seen.get(file);
      if (entry?.epoch === epoch) return entry.version;
      const version = stampOf(file);
      seen.set(file, { epoch, version });
      return version;
    };
    const snapshots = new Map();
    const host = {
      getCompilationSettings: () => options,
      getCurrentDirectory: () => slashes(config ? path.dirname(config) : folder),
      getDefaultLibFileName: (o) => ts.getDefaultLibFilePath(o),
      getScriptFileNames: () => [...this.files],
      getScriptVersion: versionOf,
      getScriptSnapshot(file) {
        const version = versionOf(file);
        const kept = snapshots.get(file);
        if (kept?.version === version) return kept.snapshot;
        const text = open.get(file)?.text ?? ts.sys.readFile(file);
        if (text === undefined) return undefined;
        const snapshot = ts.ScriptSnapshot.fromString(text);
        snapshots.set(file, { version, snapshot });
        return snapshot;
      },
      getProjectReferences: () => parsed.projectReferences,
      useCaseSensitiveFileNames: () => ts.sys.useCaseSensitiveFileNames,
      fileExists: (file) => open.has(file) || ts.sys.fileExists(file),
      readFile: ts.sys.readFile,
      readDirectory: ts.sys.readDirectory,
      directoryExists: ts.sys.directoryExists,
      getDirectories: ts.sys.getDirectories,
      realpath: ts.sys.realpath,
      getNewLine: () => "\n",
    };
    const cache = ts.createModuleResolutionCache(host.getCurrentDirectory(), (file) => (ts.sys.useCaseSensitiveFileNames ? file : file.toLowerCase()), options);
    host.getModuleResolutionCache = () => cache;
    host.resolveModuleNameLiterals = (literals, file, redirected, settings, source) =>
      literals.map((literal) =>
        ts.resolveModuleName(literal.text, file, settings, host, cache, redirected, ts.getModeForUsageLocation(source, literal, settings)),
      );
    const raw = host.getScriptSnapshot;
    this.language = createLanguage(
      [vue.createVueLanguagePlugin(ts, options, parsed.vueOptions, (id) => id), { getLanguageId: resolveFileLanguageId }],
      new FileMap(ts.sys.useCaseSensitiveFileNames),
      (file) => {
        const snapshot = raw(file);
        if (snapshot) this.language.scripts.set(file, snapshot);
        else this.language.scripts.delete(file);
      },
    );
    decorateLanguageServiceHost(ts, this.language, host);
    const { proxy, initialize } = createProxyLanguageService(ts.createLanguageService(host));
    initialize(this.language);
    this.service = proxy;
    this.forget = () => cache.clear();
  }

  get current() {
    return !this.config || this.written === stampOf(this.config);
  }
}

/** The files `config` names; Vue's reader of configurations leaves them out. */
function filesOf(config, extensions) {
  const extra = extensions.map((extension) => ({ extension: extension.slice(1), isMixedContent: true, scriptKind: ts.ScriptKind.Deferred }));
  const source = ts.readJsonConfigFile(config, ts.sys.readFile);
  return ts.parseJsonSourceFileConfigFileContent(source, ts.sys, path.posix.dirname(config), {}, config, undefined, extra).fileNames.map(slashes);
}

function stampOf(file) {
  try {
    const { mtimeMs, size } = fs.statSync(file);
    return `${mtimeMs}:${size}`;
  } catch {
    return "none";
  }
}

const projects = new Map();

function project(folder, config) {
  const key = config ?? folder;
  let found = projects.get(key);
  if (!found?.current) {
    found?.service.dispose();
    found = new Project(folder, config);
    projects.set(key, found);
  }
  return found;
}

/** Which project each open file is in, until files are opened or saved. */
const owners = new Map();

/** The project `file` is in: that of the nearest configuration, or one it refers to. */
function projectOf(file) {
  const known = owners.get(file);
  if (known?.current) return known;
  const root = slashes(process.cwd());
  const folder = path.posix.dirname(file);
  const config = [ts.findConfigFile(folder, ts.sys.fileExists, "tsconfig.json"), ts.findConfigFile(folder, ts.sys.fileExists, "jsconfig.json")]
    .filter((found) => found && slashes(found).startsWith(`${root}/`))
    .map(slashes)
    .sort((a, b) => b.length - a.length)[0];
  let found;
  if (config) {
    const nearest = project(folder, config);
    const all = [nearest, ...nearest.references.filter((reference) => ts.sys.fileExists(reference)).map((reference) => project(folder, reference))];
    found = all.find((p) => p.files.has(file)) ?? all.find((p) => p.files.size > 0) ?? nearest;
  } else {
    found = project(root, undefined);
  }
  // One written since, or left out by the configuration.
  found.files.add(file);
  owners.set(file, found);
  return found;
}

// Places

function linesOf(text) {
  const starts = [0];
  for (let at = text.indexOf("\n"); at >= 0; at = text.indexOf("\n", at + 1)) starts.push(at + 1);
  return starts;
}

const textOf = (file) => open.get(file)?.text ?? ts.sys.readFile(file) ?? "";

function offsetAt(text, { line, character }) {
  const starts = linesOf(text);
  if (line >= starts.length) return text.length;
  return Math.min(starts[line] + character, starts[line + 1] ?? text.length);
}

function rangesIn(text) {
  const starts = linesOf(text);
  const at = (offset) => {
    let [low, high] = [0, starts.length - 1];
    while (low < high) {
      const middle = (low + high + 1) >> 1;
      if (starts[middle] <= offset) low = middle;
      else high = middle - 1;
    }
    return { line: low, character: offset - starts[low] };
  };
  return ({ start, length }) => ({ start: at(start), end: at(start + length) });
}

function locations(found) {
  const ranges = new Map();
  return (found ?? []).map(({ fileName, textSpan }) => {
    if (!ranges.has(fileName)) ranges.set(fileName, rangesIn(textOf(fileName)));
    return { uri: uriOf(fileName), range: ranges.get(fileName)(textSpan) };
  });
}

// Tags and attributes of the template, of which TypeScript knows nothing before they are written

const HTML =
  "a abbr address article aside audio b blockquote br button canvas caption code col colgroup dd details dialog div dl dt em fieldset figcaption figure footer form h1 h2 h3 h4 h5 h6 header hr i iframe img input label legend li link main mark menu meter nav ol optgroup option output p picture pre progress s section select small source span strong sub summary sup svg table tbody td template textarea tfoot th thead time tr u ul video".split(" ");
const BUILTIN = ["Component", "KeepAlive", "Slot", "Suspense", "Teleport", "Transition", "TransitionGroup"];
const DIRECTIVES = ["v-if", "v-else-if", "v-else", "v-for", "v-show", "v-model", "v-on", "v-bind", "v-slot", "v-html", "v-text", "v-once", "v-pre", "v-memo", "v-cloak"];
const VOID = /\/\*[\s\S]*?\*\/|\/\/[^\n]*/g;

/** The unfinished tag of the template `offset` is in: its name, and the attribute being written. */
function tagAt(text, offset) {
  const start = text.search(/<template[\s>]/);
  if (start < 0 || offset <= start || offset > text.lastIndexOf("</template")) return null;
  let quote = "";
  let at = -1;
  // From a place that is surely no attribute's value: values hold no blank line, as a rule.
  const from = Math.max(start, text.lastIndexOf("\n\n", offset - 1));
  for (let i = from; i < offset; i++) {
    const c = text[i];
    if (at < 0) {
      if (text.startsWith("{{", i)) {
        const end = text.indexOf("}}", i);
        if (end < 0 || end >= offset) return null;
        i = end + 1;
      } else if (c === "<" && /[A-Za-z]/.test(text[i + 1] ?? "") ) at = i;
      else if (c === "<" && i === offset - 1) at = i;
    } else if (quote) {
      if (c === quote) quote = "";
    } else if (c === '"' || c === "'") quote = c;
    else if (c === ">") at = -1;
  }
  if (at < 0 || quote) return null;
  const inside = text.slice(at + 1, offset);
  if (/^[\w.-]*$/.test(inside)) return { name: null, start: at + 1 };
  const word = /(?:^|\s)([@:#\w.-]*)$/.exec(inside);
  return word ? { name: /^[\w.-]+/.exec(inside)[0], start: offset - word[1].length } : null;
}

/** The components the script imports: `import Card from "./Card.vue"`, by name. */
function imported(text) {
  const script = [...text.matchAll(/<script[^>]*>([\s\S]*?)<\/script/g)].map((match) => match[1]).join("\n").replace(VOID, "");
  const found = new Map();
  for (const [, name, , , from] of script.matchAll(/\bimport\s+(?!type\b)([A-Z][\w$]*)?(\s*,\s*)?(\{[^}]*\})?\s*from\s*["']([^"']+)["']/g)) {
    if (name) found.set(name, { from, name: "default" });
  }
  for (const [, names, from] of script.matchAll(/\bimport\s+(?:[\w$]+\s*,\s*)?\{([^}]*)\}\s*from\s*["']([^"']+)["']/g)) {
    for (const part of names.split(",")) {
      const [name, as] = part.trim().split(/\s+as\s+/);
      if (/^[A-Z]/.test(as ?? name)) found.set(as ?? name, { from, name });
    }
  }
  return found;
}

const camel = (name) => name.replace(/-(\w)/g, (_, c) => c.toUpperCase());
const pascal = (name) => camel(name).replace(/^\w/, (c) => c.toUpperCase());
const kebab = (name) => name.replace(/([a-z\d])([A-Z])/g, "$1-$2").toLowerCase();

/** What can be given to the component `tag` of `file`, asked of TypeScript by a file that uses it. */
function attributes(file, tag) {
  const component = imported(textOf(file)).get(pascal(tag));
  if (!component) return [];
  const { service, files } = projectOf(file);
  const probe = path.posix.join(path.posix.dirname(file), "__devforge_probe.ts");
  const text = `import { ${component.name} as C } from ${JSON.stringify(component.from)};
declare const p: (typeof C extends new (...a: any) => { $props: infer P } ? P : typeof C extends (p: infer P, ...a: any) => any ? P : {});
p.`;
  open.set(probe, { text, stamp: ++stamps });
  files.add(probe);
  try {
    const own = service.getCompletionsAtPosition(probe, text.length, {})?.entries ?? [];
    return own.filter((entry) => entry.kind !== "warning").map((entry) => entry.name.replace(/^["']|["']$/g, ""));
  } finally {
    open.delete(probe);
    files.delete(probe);
  }
}

/** Completions for the tag or attribute at `offset`, or null when none is written there. */
function inTemplate(file, text, offset) {
  const tag = tagAt(text, offset);
  if (!tag) return null;
  const range = rangesIn(text)({ start: tag.start, length: offset - tag.start });
  const item = (label, kind, order, insert = label) => ({ label, kind, sortText: `${order}${label}`, textEdit: { range, newText: insert } });
  if (tag.name === null) {
    return [...[...imported(text).keys()].map((name) => item(name, 7, 0)), ...HTML.map((name) => item(name, 10, 1)), ...BUILTIN.map((name) => item(name, 7, 2))];
  }
  const written = text.slice(tag.start, offset);
  const hidden = /^(?:onVnode|key$|ref$|ref_|class$|style$|\$)/;
  const own = attributes(file, tag.name).filter((name) => !hidden.test(name));
  const items = [];
  for (const name of own) {
    const event = /^on[A-Z]/.test(name) ? name[2].toLowerCase() + name.slice(3) : null;
    if (event !== null) items.push(item(`@${kebab(event)}`, 23, 0));
    else {
      items.push(item(`:${kebab(name)}`, 5, 0));
      if (!written.startsWith(":")) items.push(item(kebab(name), 5, 1));
    }
  }
  const common = ["class", "style", "key", "ref", "id"];
  return [
    ...items,
    ...DIRECTIVES.map((name) => item(name, 14, 2)),
    ...common.flatMap((name) => [item(name, 5, 3), item(`:${name}`, 5, 3)]),
    ...(own.length === 0 ? ["@click", "@input", "@change", "@submit", "@keydown", "@blur", "@focus"].map((name) => item(name, 23, 3)) : []),
  ];
}

// Answers

const KINDS = {
  keyword: 14, "primitive type": 14, var: 6, let: 6, const: 21, "local var": 6, alias: 9, parameter: 6, property: 10, getter: 10, setter: 10,
  function: 3, "local function": 3, method: 2, construct: 2, constructor: 4, class: 7, "local class": 7, interface: 8, type: 7, enum: 13,
  "enum member": 20, module: 9, script: 17, directory: 19, string: 21, "type parameter": 25,
};

const plain = (parts) => ts.displayPartsToString(parts ?? []);

function documentation({ documentation, tags }) {
  const told = (tags ?? []).map((tag) => {
    const text = plain(tag.text);
    return `*@${tag.name}*${text ? ` ${tag.name === "example" ? `\n\`\`\`ts\n${text}\n\`\`\`` : text}` : ""}`;
  });
  return [plain(documentation), ...told].filter(Boolean).join("\n\n");
}

const own = (name) => !name.startsWith("__VLS_") && name !== "__devforge_probe";

function completion({ file, text, offset, context }) {
  const inside = inTemplate(file, text, offset);
  if (inside) return inside;
  // Written to start a tag or an attribute, which this is not.
  if (context?.triggerCharacter && !['.', '"', "'", "`", "/"].includes(context.triggerCharacter)) return null;
  const found = projectOf(file).service.getCompletionsAtPosition(file, offset, {
    includeCompletionsWithInsertText: true,
    ...(context?.triggerCharacter ? { triggerCharacter: context.triggerCharacter } : {}),
  });
  const range = rangesIn(text);
  return {
    isIncomplete: false,
    items: (found?.entries ?? []).filter((entry) => own(entry.name)).map((entry) => {
      const span = entry.replacementSpan ?? found.optionalReplacementSpan;
      const typed = span && offset >= span.start ? { start: span.start, length: offset - span.start } : null;
      return {
        label: entry.name,
        kind: KINDS[entry.kind] ?? 1,
        sortText: entry.sortText,
        ...(entry.insertText ? { filterText: entry.insertText } : {}),
        ...(entry.kindModifiers?.includes("deprecated") ? { tags: [1] } : {}),
        ...(typed ? { textEdit: { range: range(typed), newText: entry.insertText ?? entry.name } } : { insertText: entry.insertText ?? entry.name }),
      };
    }),
  };
}

const ANSWERS = {
  "textDocument/completion": completion,
  "textDocument/hover"({ file, text, offset }) {
    const info = projectOf(file).service.getQuickInfoAtPosition(file, offset);
    if (!info) return null;
    const value = [`\`\`\`ts\n${plain(info.displayParts)}\n\`\`\``, documentation(info)].filter(Boolean).join("\n\n");
    return { contents: { kind: "markdown", value }, range: rangesIn(text)(info.textSpan) };
  },
  "textDocument/definition": ({ file, offset }) => locations(projectOf(file).service.getDefinitionAtPosition(file, offset)),
  "textDocument/typeDefinition": ({ file, offset }) => locations(projectOf(file).service.getTypeDefinitionAtPosition(file, offset)),
  "textDocument/implementation": ({ file, offset }) => locations(projectOf(file).service.getImplementationAtPosition(file, offset)),
  "textDocument/references": ({ file, offset }) =>
    locations((projectOf(file).service.findReferences(file, offset) ?? []).flatMap((symbol) => symbol.references)),
  "textDocument/prepareRename"({ file, text, offset }) {
    const info = projectOf(file).service.getRenameInfo(file, offset, {});
    return info.canRename ? { range: rangesIn(text)(info.triggerSpan), placeholder: info.displayName } : null;
  },
  "textDocument/rename"({ file, offset, newName }) {
    const found = projectOf(file).service.findRenameLocations(file, offset, false, false, { providePrefixAndSuffixTextForRename: true }) ?? [];
    const changes = {};
    locations(found).forEach(({ uri, range }, index) => {
      const { prefixText = "", suffixText = "" } = found[index];
      (changes[uri] ??= []).push({ range, newText: `${prefixText}${newName}${suffixText}` });
    });
    return { changes };
  },
  "textDocument/signatureHelp"({ file, offset }) {
    const help = projectOf(file).service.getSignatureHelpItems(file, offset, {});
    if (!help) return null;
    const signatures = help.items.map((item) => {
      const separator = plain(item.separatorDisplayParts);
      let label = plain(item.prefixDisplayParts);
      const parameters = item.parameters.map((parameter, index) => {
        if (index > 0) label += separator;
        const start = label.length;
        label += plain(parameter.displayParts);
        return { label: [start, label.length], documentation: plain(parameter.documentation) };
      });
      label += plain(item.suffixDisplayParts);
      return { label, parameters, documentation: { kind: "markdown", value: documentation(item) } };
    });
    return { signatures, activeSignature: help.selectedItemIndex, activeParameter: help.argumentIndex };
  },
};

const SEVERITY = { [ts.DiagnosticCategory.Error]: 1, [ts.DiagnosticCategory.Warning]: 2, [ts.DiagnosticCategory.Message]: 3, [ts.DiagnosticCategory.Suggestion]: 4 };

function problems(file) {
  const { service } = projectOf(file);
  const range = rangesIn(textOf(file));
  return [...service.getSyntacticDiagnostics(file), ...service.getSemanticDiagnostics(file)]
    .filter((problem) => problem.start !== undefined && (!problem.file || slashes(problem.file.fileName) === file))
    .map((problem) => ({
      range: range({ start: problem.start, length: problem.length ?? 0 }),
      severity: SEVERITY[problem.category] ?? 1,
      code: problem.code,
      source: "vue",
      message: ts.flattenDiagnosticMessageText(problem.messageText, "\n"),
      ...(problem.reportsDeprecated ? { tags: [2] } : {}),
    }));
}

/** Checks the open components once typing pauses, one at a time so that questions come between. */
let checking = null;
function check() {
  clearTimeout(checking);
  const left = [...open.keys()];
  const next = () => {
    const file = left.shift();
    if (file === undefined) return;
    const document = open.get(file);
    if (document) {
      try {
        send({ method: "textDocument/publishDiagnostics", params: { uri: document.uri, version: document.version, diagnostics: problems(file) } });
      } catch (error) {
        console.error(error);
      }
    }
    checking = setTimeout(next, 0);
  };
  checking = setTimeout(next, 300);
}

/** Files may have come and gone: they are found anew. */
function afresh() {
  looked = 0;
  owners.clear();
  for (const { forget } of projects.values()) forget();
}

const TOLD = {
  "textDocument/didOpen"({ textDocument: { uri, version, text } }) {
    open.set(fileOf(uri), { uri, version, text, stamp: ++stamps });
    afresh();
    check();
  },
  "textDocument/didChange"({ textDocument: { uri, version }, contentChanges }) {
    const document = open.get(fileOf(uri));
    if (!document) return;
    let { text } = document;
    for (const change of contentChanges) {
      text = change.range ? text.slice(0, offsetAt(text, change.range.start)) + change.text + text.slice(offsetAt(text, change.range.end)) : change.text;
    }
    open.set(fileOf(uri), { uri, version, text, stamp: ++stamps });
    check();
  },
  "textDocument/didSave"() {
    afresh();
    check();
  },
  "textDocument/didClose"({ textDocument: { uri } }) {
    open.delete(fileOf(uri));
    send({ method: "textDocument/publishDiagnostics", params: { uri, diagnostics: [] } });
  },
  exit: () => process.exit(0),
};

const CAPABILITIES = {
  positionEncoding: "utf-16",
  textDocumentSync: { openClose: true, change: 2, save: true },
  completionProvider: { triggerCharacters: [".", '"', "'", "/", "<", ":", "@", " "] },
  hoverProvider: true,
  definitionProvider: true,
  typeDefinitionProvider: true,
  implementationProvider: true,
  referencesProvider: true,
  renameProvider: { prepareProvider: true },
  signatureHelpProvider: { triggerCharacters: ["(", ","] },
};

function send(message) {
  const body = Buffer.from(JSON.stringify({ jsonrpc: "2.0", ...message }));
  output(`Content-Length: ${body.length}\r\n\r\n`);
  output(body);
}

function handle({ id, method, params }) {
  if (id === undefined) return void TOLD[method]?.(params);
  if (method === undefined) return;
  if (method === "initialize") return send({ id, result: { capabilities: CAPABILITIES } });
  if (method === "shutdown") return send({ id, result: null });
  const answer = ANSWERS[method];
  if (!answer) return send({ id, error: { code: -32601, message: method } });
  look();
  const file = fileOf(params.textDocument.uri);
  const text = textOf(file);
  send({ id, result: answer({ ...params, file, text, offset: offsetAt(text, params.position) }) ?? null });
}

let input = Buffer.alloc(0);
process.stdin.on("data", (chunk) => {
  input = Buffer.concat([input, chunk]);
  for (;;) {
    const end = input.indexOf("\r\n\r\n");
    if (end < 0) return;
    const length = Number(/content-length: *(\d+)/i.exec(input.toString("latin1", 0, end))?.[1]);
    if (input.length < end + 4 + length) return;
    const message = JSON.parse(input.toString("utf8", end + 4, end + 4 + length));
    input = input.subarray(end + 4 + length);
    try {
      handle(message);
    } catch (error) {
      console.error(error);
      if (message.id !== undefined) send({ id: message.id, error: { code: -32603, message: String(error?.message ?? error) } });
    }
  }
});
process.stdin.on("end", () => process.exit(0));
