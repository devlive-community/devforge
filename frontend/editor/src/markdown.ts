// Markdown of hovers and documentation, read with markdown-it (CommonMark): language servers
// mix HTML into it (Javadoc is HTML), which markdown-it passes through; the editor sanitizes
// the result before showing it (see `markdownElement`).

import MarkdownIt from "markdown-it";

const reader = new MarkdownIt({
  html: true,
  linkify: false,
  typographer: false,
});

// Links may name a language server's own places (`jdt://...`) and files, which the editor
// opens itself; only what runs code is refused. Their addresses stay as written: a server's
// URI carries encoded parts it reads back as they are.
reader.validateLink = (url: string) =>
  !/^\s*(javascript|vbscript|data):/i.test(url);
reader.normalizeLink = (url: string) => url;

/** Block tags a server may wrap Markdown in (`<dl><dd>* [a](b)</dd></dl>` in Javadoc). */
const BLOCK_TAG = /<\/?(?:address|article|aside|blockquote|dd|details|div|dl|dt|figure|footer|h[1-6]|header|li|ol|p|section|summary|table|tbody|td|tfoot|th|thead|tr|ul)(?:\s[^<>]*)?>/gi;

/**
 * `markdown` with blank lines around its block tags, outside code. In CommonMark the lines
 * after a block tag are HTML until a blank line, Markdown in them left as text; servers write
 * Markdown inside such tags, meant to be read.
 */
export function separateHtmlBlocks(markdown: string): string {
  // Fenced blocks and code spans stay as they are.
  const parts = markdown.split(/(^[ \t]*(?:```|~~~)[\s\S]*?^[ \t]*(?:```|~~~)[^\n]*$|`+[^`\n][^`]*?`+)/m);
  return parts
    .map((part, i) => (i % 2 === 1 ? part : part.replace(BLOCK_TAG, (tag) => `\n\n${tag}\n\n`)))
    .join("")
    .replace(/\n{3,}/g, "\n\n");
}

const FENCE = /^[ \t]*(?:```|~~~)/;
const LIST_ITEM = /^[ \t]*(?:[*+-]|\d+[.)])[ \t]/;

/**
 * `markdown` with its indented blocks moved back to the margin, outside fences and lists.
 * Servers write code in fences; the HTML converters they read documentation with indent what
 * a block tag holds (Javadoc's `<dd>`: a See Also list, a specification's link), which
 * CommonMark would read as code and show as written.
 */
export function dedentIndentedBlocks(markdown: string): string {
  const lines = markdown.split("\n");
  let fenced = false;
  let previous = ""; // the last line that is not blank, before a blank one
  let blankBefore = true;
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i] ?? "";
    if (FENCE.test(line)) {
      fenced = !fenced;
    }
    if (fenced || FENCE.test(line)) {
      previous = line;
      blankBefore = false;
      continue;
    }
    if (line.trim() === "") {
      blankBefore = true;
      continue;
    }
    const indented = /^(?: {4}|\t)/.test(line);
    if (indented && blankBefore && !LIST_ITEM.test(previous) && !/^[ \t]/.test(previous)) {
      // The block runs to the next blank line.
      let end = i;
      while (end < lines.length && (lines[end] ?? "").trim() !== "") end++;
      const block = lines.slice(i, end);
      const indent = Math.min(...block.map((l) => /^[ \t]*/.exec(l)?.[0].length ?? 0));
      for (let j = i; j < end; j++) lines[j] = (lines[j] ?? "").slice(indent);
      previous = lines[end - 1] ?? "";
      i = end - 1;
      blankBefore = false;
      continue;
    }
    previous = line;
    blankBefore = false;
  }
  return lines.join("\n");
}

/**
 * Link targets whose `(` a server encoded and whose `)` it left as written
 * (`[a](Object.html#toString%28))`, a Javadoc anchor), with the `)` encoded too: written, it
 * ends the link.
 */
export function encodeHalfEncodedParens(markdown: string): string {
  return markdown.replace(/(\]\([^()\s]*%28)\)/g, "$1%29");
}

/** Has blocks of code say their language (`data-language`), as classes do not stay. */
function nameLanguages(markdown: typeof reader): void {
  markdown.core.ruler.push("languages", (state) => {
    for (const token of state.tokens) {
      const language = token.type === "fence" ? token.info.trim().split(/\s+/)[0] : "";
      if (language) token.attrSet("data-language", language.toLowerCase());
    }
  });
}

/**
 * What a model writes is read as Markdown only: HTML in it is shown as text, never run or
 * laid out, and addresses written plainly become links.
 */
const modelReader = new MarkdownIt({
  html: false,
  linkify: true,
  typographer: false,
});
modelReader.validateLink = reader.validateLink;
nameLanguages(modelReader);

/** The HTML of a model's `markdown`, not yet sanitized. */
export function renderModelMarkdown(markdown: string): string {
  return modelReader.render(markdown);
}

/** Of a document the user writes: HTML in it counts, and plain addresses become links. */
const documentReader = new MarkdownIt({
  html: true,
  linkify: true,
  typographer: false,
});
documentReader.validateLink = reader.validateLink;
documentReader.normalizeLink = reader.normalizeLink;
nameLanguages(documentReader);

/** The name a heading is linked by (`#getting-started`), as code hosts make it. */
export function headingName(text: string): string {
  return text
    .trim()
    .toLowerCase()
    .replace(/[^\p{L}\p{M}\p{N}\p{Pc}\- ]/gu, "")
    .replace(/ /g, "-");
}

// Blocks say which line they begin on (`data-line`, from 0), headings get their names as ids,
// and `[ ]` and `[x]` at the start of a list's item become boxes.
documentReader.core.ruler.push("document", (state) => {
  const names = new Map<string, number>();
  state.tokens.forEach((token, i) => {
    if (token.map && token.nesting >= 0 && token.type !== "inline") token.attrSet("data-line", String(token.map[0]));
    const inline = state.tokens[i + 1];
    if (token.type === "heading_open" && inline) {
      const text = (inline.children ?? []).filter((t) => t.type === "text" || t.type === "code_inline").map((t) => t.content).join("");
      const name = headingName(text);
      const used = names.get(name) ?? 0;
      names.set(name, used + 1);
      token.attrSet("id", used > 0 ? `${name}-${used}` : name);
    }
    if (token.type === "list_item_open" && state.tokens[i + 2]?.type === "inline") {
      const first = state.tokens[i + 2]?.children?.[0];
      const box = first?.type === "text" ? /^\[([ xX])\]\s/.exec(first.content) : null;
      if (first && box) first.content = `${box[1] === " " ? "\u2610" : "\u2611"} ${first.content.slice(box[0].length)}`;
    }
  });
});

/** The HTML of a document's `markdown`, not yet sanitized. */
export function renderDocumentMarkdown(markdown: string): string {
  return documentReader.render(markdown);
}

/** The HTML of `markdown`, not yet sanitized. */
export function renderMarkdown(markdown: string): string {
  return reader.render(
    separateHtmlBlocks(dedentIndentedBlocks(encodeHalfEncodedParens(markdown))),
  );
}

/**
 * Where in the IDE a link goes, when it goes to something the IDE opens: the local path of a
 * `file:` URI; for a language server's own scheme (`jdt://...`), the path the core keeps such a
 * place under (`<scheme>:///<the URI encoded>/<name>`, as `devforge-lsp-bridge` writes it).
 * None for the web and for anything else.
 */
export function linkPath(href: string): string | null {
  if (href.startsWith("file:")) {
    try {
      return decodeURIComponent(new URL(href).pathname);
    } catch {
      return null;
    }
  }
  const scheme = /^([a-z][a-z0-9+.-]*):\/\//i.exec(href)?.[1];
  if (!scheme || /^(https?|mailto|ftp)$/i.test(scheme)) return null;
  const path = href.slice(scheme.length + 3).split(/[?#]/)[0] ?? "";
  const last = path.split("/").filter(Boolean).at(-1) ?? scheme;
  const name = last.endsWith(".class")
    ? `${last.slice(0, -".class".length)}.java`
    : last;
  let encoded = "";
  for (const byte of new TextEncoder().encode(href)) {
    const char = String.fromCharCode(byte);
    encoded += /[A-Za-z0-9\-._~]/.test(char)
      ? char
      : `%${byte.toString(16).toUpperCase().padStart(2, "0")}`;
  }
  return `${scheme.toLowerCase()}:///${encoded}/${name}`;
}

/**
 * A path as people read it: a place a language server names, kept as
 * `<scheme>:///<the URI encoded>/<name>` (see `linkPath`), as that URI without its query
 * (`jdt://contents/java.base/java.lang/String.class`); any other path as it is.
 */
export function displayPath(path: string): string {
  const kept = /^[a-z][a-z0-9+.-]*:\/\/\/([^/]+)\/[^/]+$/i.exec(path)?.[1];
  if (!kept) return path;
  try {
    const uri = decodeURIComponent(kept);
    return /^[a-z][a-z0-9+.-]*:\/\//i.test(uri) ? (uri.split(/[?#]/)[0] ?? uri) : path;
  } catch {
    return path;
  }
}
