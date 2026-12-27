// A notebook as other files: a script of its code, or a Markdown document with its outputs.

import { codeName, joined, kernelOf, shown } from "./document.js";

const SLASHES = new Set([".js", ".ts", ".java", ".kt", ".scala", ".go", ".rs", ".c", ".cpp", ".cs"]);

/** The end of the names of scripts in the notebook's language, such as `.py`. */
const ending = (notebook) => /\.[^.]*$/.exec(codeName(notebook))[0];

/** `path`'s name with `end` in place of its own ending. */
export const named = (path, end) => path.split(/[\\/]/).at(-1).replace(/\.ipynb$/i, "") + end;

const commented = (text, mark) =>
  text
    .split("\n")
    .map((line) => (line ? `${mark} ${line}` : mark))
    .join("\n");

/** The code as a script whose parts other tools show as cells; the other cells are comments. */
export function script(notebook) {
  const end = ending(notebook);
  const mark = SLASHES.has(end) ? "//" : "#";
  const python = end === ".py";
  const parts = notebook.cells
    .filter((cell) => cell.source.trim())
    .map(({ type, source }) => {
      if (type !== "code") return `${mark} %% [${type}]\n${commented(source, mark)}`;
      // Lines only a notebook can run.
      const all = python && source.trimStart().startsWith("%%");
      const code = all ? commented(source, mark) : python ? source.replace(/^(\s*)([%!].*)$/gm, `$1${mark} $2`) : source;
      return `${mark} %%\n${code}`;
    });
  return { end, text: `${parts.map((part) => part.trimEnd()).join("\n\n")}\n` };
}

const COLORS = /\x1b\[[0-9;]*[A-Za-z]/g;

function fenced(text, language = "") {
  const longest = Math.max(2, ...(text.match(/`{3,}/g) ?? []).map((ticks) => ticks.length));
  const fence = "`".repeat(longest + 1);
  return `${fence}${language}\n${text.replace(/\n$/, "")}\n${fence}`;
}

function output(output, picture) {
  if (output.output_type === "stream") return fenced(joined(output.text).replace(COLORS, ""), "text");
  if (output.output_type === "error") return fenced((output.traceback?.join("\n") || `${output.ename}: ${output.evalue}`).replace(COLORS, ""), "text");
  const { kind, value } = shown(output.data ?? {});
  if (kind === "picture") return `![${picture}](${value})`;
  if (kind === "markdown") return value.trim();
  // An empty line would end it.
  if (kind === "html") return value.replace(/<(script|style)\b[\s\S]*?(<\/\1\s*>|$)/gi, "").replace(/\n\s*\n/g, "\n").trim();
  return value ? fenced(value, "text") : "";
}

/** The notebook as a Markdown document, pictures inside it; `picture` names each. */
export function markdown(notebook, picture) {
  const language = kernelOf(notebook).language || "python";
  const parts = notebook.cells.flatMap(({ type, source, outputs }) => {
    if (type === "markdown") return [source.trim()];
    if (type === "raw") return source.trim() ? [fenced(source)] : [];
    return [...(source.trim() ? [fenced(source, language)] : []), ...outputs.map((one) => output(one, picture))];
  });
  return { end: ".md", text: `${parts.filter(Boolean).join("\n\n")}\n` };
}
