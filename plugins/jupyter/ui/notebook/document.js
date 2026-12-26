// A notebook's text (nbformat 4) as cells, and back. Cells nobody changed keep the very text
// they have in the file, so that a small change stays one in version control; a changed cell is
// written the way Jupyter writes it.

/** A new notebook: what an empty file is taken for. */
const EMPTY = `{
 "cells": [
  {
   "cell_type": "code",
   "execution_count": null,
   "id": "@",
   "metadata": {},
   "outputs": [],
   "source": []
  }
 ],
 "metadata": {},
 "nbformat": 4,
 "nbformat_minor": 5
}
`;

const SPACE = /\s/;

/** Where the JSON value that starts at `at` ends. The text is known to be valid. */
function endOf(text, at) {
  let depth = 0;
  for (let i = at; i < text.length; i += 1) {
    const c = text[i];
    if (c === '"') {
      for (i += 1; text[i] !== '"'; i += 1) if (text[i] === "\\") i += 1;
      if (depth === 0) return i + 1;
    } else if (c === "[" || c === "{") {
      depth += 1;
    } else if (c === "]" || c === "}") {
      if (depth === 0) return i;
      depth -= 1;
      if (depth === 0) return i + 1;
    } else if (depth === 0 && (c === "," || SPACE.test(c))) {
      return i;
    }
  }
  return text.length;
}

function skip(text, at) {
  while (SPACE.test(text[at] ?? "")) at += 1;
  return at;
}

/** The spans of the values in the object or array at `at`; those of an object with their key. */
function parts(text, at) {
  const object = text[at] === "{";
  const found = [];
  let i = skip(text, at + 1);
  while (i < text.length && text[i] !== "}" && text[i] !== "]") {
    let key = null;
    if (object) {
      const end = endOf(text, i);
      key = JSON.parse(text.slice(i, end));
      i = skip(text, skip(text, end) + 1);
    }
    const to = endOf(text, i);
    found.push({ key, from: i, to });
    i = skip(text, to);
    if (text[i] === ",") i = skip(text, i + 1);
  }
  return { found, end: i };
}

export function randomId() {
  return Array.from(crypto.getRandomValues(new Uint8Array(4)), (n) => n.toString(16).padStart(2, "0")).join("");
}

export const joined = (text) => (Array.isArray(text) ? text.join("") : typeof text === "string" ? text : "");

/** Text as Jupyter keeps it: its lines, each with its end. */
export const lines = (text) => text.match(/[^\n]*\n|[^\n]+$/g) ?? [];

function cellOf(raw, key) {
  const json = JSON.parse(raw);
  const type = ["code", "markdown", "raw"].includes(json.cell_type) ? json.cell_type : "raw";
  return { key, raw, json, type, source: joined(json.source), outputs: json.outputs ?? [], count: json.execution_count ?? null, displays: [] };
}

/**
 * The notebook in `text`; null when it is none, or of a version before 4. Cells `before` had
 * keep their keys: those with the same text, then those with the same id, then by place.
 */
export function parse(text, before = null) {
  const whole = text.trim() ? text : EMPTY.replace("@", randomId());
  let json;
  try {
    json = JSON.parse(whole);
  } catch {
    return null;
  }
  if (!json || !Array.isArray(json.cells) || json.nbformat !== 4) return null;
  const start = skip(whole, 0);
  // Of a key given twice the last counts, as for JSON.parse.
  const member = (name) => parts(whole, start).found.findLast(({ key }) => key === name);
  const cellsAt = member("cells");
  const metadataAt = member("metadata") ?? null;
  const { found, end } = parts(whole, cellsAt.from);
  const lead = found.length > 0 ? whole.slice(cellsAt.from + 1, found[0].from) : "\n  ";
  const trail = found.length > 0 ? whole.slice(found.at(-1).to, end) : "\n ";
  const between = found.length > 1 ? whole.slice(found[0].to, found[1].from) : `,${lead}`;
  const inner = /\n([ \t]*)$/.exec(lead)?.[1] ?? null;
  const ids = (json.nbformat_minor ?? 0) >= 5;

  const raws = found.map(({ from, to }) => whole.slice(from, to));
  const old = [...(before?.cells ?? [])];
  const cells = raws.map((raw) => {
    const same = old.findIndex((cell) => cell && cell.raw === raw);
    if (same < 0) return null;
    const [cell] = old.splice(same, 1, null);
    return cell;
  });
  const used = new Set(cells.filter(Boolean).map((cell) => cell.key));
  raws.forEach((raw, index) => {
    if (cells[index]) return;
    const { id } = json.cells[index];
    let at = id ? old.findIndex((cell) => cell && cell.json.id === id) : -1;
    if (at < 0 && !id && old[index]) at = index;
    let key = at >= 0 ? old[at].key : id;
    if (at >= 0) old[at] = null;
    if (!key || used.has(key)) key = randomId();
    used.add(key);
    cells[index] = cellOf(raw, key);
  });
  return { text: whole, cellsAt, metadataAt, metadata: json.metadata ?? {}, lead, trail, between, inner, ids, cells };
}

const sorted = (value) => {
  if (Array.isArray(value)) return value.map(sorted);
  if (!value || typeof value !== "object") return value;
  return Object.fromEntries(
    Object.keys(value)
      .sort()
      .map((key) => [key, sorted(value[key])]),
  );
};

/** `value` as text whose first line stands `inner` in; on one line where the file has no lines. */
function written(value, inner, levels) {
  if (inner === null) return JSON.stringify(sorted(value));
  const unit = inner.slice(0, Math.max(1, Math.floor(inner.length / levels)));
  return JSON.stringify(sorted(value), null, unit).replaceAll("\n", `\n${inner}`);
}

/** The text of `notebook`. */
export function print(notebook) {
  const { text, cellsAt, metadataAt, lead, trail, between, cells, changedMetadata } = notebook;
  const list = cells.length > 0 ? `[${lead}${cells.map((cell) => cell.raw).join(between)}${trail}]` : "[]";
  const edits = [[cellsAt, list]];
  if (changedMetadata && metadataAt) edits.push([metadataAt, changedMetadata]);
  edits.sort(([a], [b]) => a.from - b.from);
  let out = "";
  let at = 0;
  for (const [{ from, to }, put] of edits) {
    out += text.slice(at, from) + put;
    at = to;
  }
  return out + text.slice(at);
}

const LINED = (mime) => mime.startsWith("text/") || mime === "application/javascript" || mime === "image/svg+xml";

/** An output as the file keeps it: long texts as their lines. */
function kept(output) {
  if (output.output_type === "stream") return { ...output, text: lines(joined(output.text)) };
  if (!output.data) return output;
  const data = Object.entries(output.data).map(([mime, value]) => [mime, LINED(mime) && typeof value === "string" ? lines(value) : value]);
  return { ...output, data: Object.fromEntries(data) };
}

function rebuilt(notebook, cell) {
  const { cell_type: _type, source: _source, outputs: _outputs, execution_count: _count, attachments, ...rest } = cell.json;
  const json = {
    ...rest,
    metadata: rest.metadata ?? {},
    cell_type: cell.type,
    source: lines(cell.source),
    ...(attachments && cell.type !== "code" ? { attachments } : {}),
    ...(cell.type === "code" ? { outputs: cell.outputs.map(kept), execution_count: cell.count } : {}),
  };
  return { ...cell, json, raw: written(json, notebook.inner, 2) };
}

/** `notebook` with `change` made to the cell `key`: its source, type, outputs or count. */
export function change(notebook, key, change) {
  const cells = notebook.cells.map((cell) => (cell.key === key ? rebuilt(notebook, { ...cell, ...change }) : cell));
  return { ...notebook, cells };
}

/** `notebook` with a new cell at `index`, and the cell's key. */
export function insert(notebook, index, type, source = "") {
  const key = randomId();
  const json = { metadata: {}, ...(notebook.ids ? { id: key } : {}) };
  const cell = rebuilt(notebook, { key, json, type, source, outputs: [], count: null, displays: [] });
  return [{ ...notebook, cells: notebook.cells.toSpliced(index, 0, cell) }, key];
}

export function remove(notebook, key) {
  return { ...notebook, cells: notebook.cells.filter((cell) => cell.key !== key) };
}

/** `notebook` with the cell `key` moved by `steps`. */
export function move(notebook, key, steps) {
  const from = notebook.cells.findIndex((cell) => cell.key === key);
  const to = from + steps;
  if (from < 0 || to < 0 || to >= notebook.cells.length) return notebook;
  return { ...notebook, cells: notebook.cells.toSpliced(from, 1).toSpliced(to, 0, notebook.cells[from]) };
}

/** `notebook` naming `kernel` as the one it is for. */
export function withKernel(notebook, { spec, name, language }) {
  const now = notebook.metadata.kernelspec;
  if (!notebook.metadataAt || (now?.name === spec && now?.language === language)) return notebook;
  const metadata = { ...notebook.metadata, kernelspec: { display_name: name, language, name: spec } };
  // What an earlier kernel of another language said of itself.
  if (metadata.language_info && metadata.language_info.name !== language) delete metadata.language_info;
  const inner = notebook.inner === null ? null : notebook.inner.slice(0, Math.ceil(notebook.inner.length / 2));
  return { ...notebook, metadata, changedMetadata: written(metadata, inner, 1) };
}

/** What the notebook says of its kernel: the language, and the name Jupyter knows it by. */
export function kernelOf({ metadata }) {
  const language = metadata.kernelspec?.language || metadata.language_info?.name || "";
  return { language: String(language).toLowerCase(), spec: metadata.kernelspec?.name ?? "" };
}

const ENDS = { python: ".py", r: ".r", julia: ".jl", javascript: ".js", typescript: ".ts", java: ".java", kotlin: ".kt", scala: ".scala", go: ".go", rust: ".rs", ruby: ".rb", bash: ".sh" };

/** A file name whose grammar is that of the notebook's code. */
export function codeName(notebook) {
  const { language } = kernelOf(notebook);
  const own = notebook.metadata.language_info?.file_extension;
  return `cell${own || ENDS[language || "python"] || ".txt"}`;
}

/** A line written over itself (`\r`, as progress bars do) as it looks in the end. */
function overwritten(line) {
  const end = /\r*$/.exec(line)[0];
  const body = line.slice(0, line.length - end.length);
  // Colors take no place, so what covers what is not to be told from the text alone.
  if (!body.includes("\r") || body.includes("\x1b")) return line;
  return body.split("\r").reduce((shown, next) => next + shown.slice(next.length), "") + end;
}

/** `outputs` with `output` after them; text of the same stream continues. */
export function append(outputs, output) {
  if (output.output_type !== "stream") return [...outputs, output];
  const last = outputs.at(-1);
  const goesOn = last?.output_type === "stream" && last.name === output.name;
  const text = (goesOn ? joined(last.text) : "") + joined(output.text);
  // Only the lines the new text touches can change.
  const from = goesOn ? joined(last.text).lastIndexOf("\n") + 1 : 0;
  const now = text.slice(from).split("\n").map(overwritten).join("\n");
  const whole = { ...output, text: text.slice(0, from) + now };
  return goesOn ? [...outputs.slice(0, -1), whole] : [...outputs, whole];
}

const PICTURES = ["image/png", "image/jpeg", "image/gif", "image/webp"];

/**
 * How to show what a cell displayed: `{kind, value, mime?}`, the richest way there is without
 * running scripts. `scripts` tells that a better one would need them.
 */
export function shown(data) {
  const text = (mime) => joined(data[mime]);
  const html = text("text/html");
  const scripted = /<script\b/i.test(html);
  const scripts = scripted || "application/vnd.jupyter.widget-view+json" in data || "application/javascript" in data;
  const picture = PICTURES.find((mime) => data[mime]);
  if (html && !scripted) return { kind: "html", value: html, scripts: false };
  if (text("text/markdown")) return { kind: "markdown", value: text("text/markdown"), scripts: false };
  if (text("image/svg+xml")) return { kind: "picture", mime: "image/svg+xml", value: `data:image/svg+xml,${encodeURIComponent(text("image/svg+xml"))}`, scripts: false };
  if (picture) return { kind: "picture", mime: picture, value: `data:${picture};base64,${text(picture).replace(/\s/g, "")}`, scripts: false };
  if (scripted && html.replace(/<(script|style)\b[\s\S]*?<\/\1\s*>/gi, "").replace(/<[^>]*>/g, "").trim()) return { kind: "html", value: html, scripts };
  if (text("text/latex")) return { kind: "text", value: text("text/latex"), scripts };
  if (data["application/json"] !== undefined) return { kind: "text", value: JSON.stringify(data["application/json"], null, 2), scripts };
  return { kind: "text", value: text("text/plain"), scripts };
}
