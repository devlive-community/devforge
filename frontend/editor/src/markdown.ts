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

/** The HTML of `markdown`, not yet sanitized. */
export function renderMarkdown(markdown: string): string {
  return reader.render(separateHtmlBlocks(markdown));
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
