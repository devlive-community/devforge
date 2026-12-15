// Where a name is declared in a file's text, found without a parser: for a place a language
// server gives without pointing at the name, such as the top of a library class it decompiled.

/** Words that come before a name without declaring it. */
const NOT_TYPES = new Set(["return", "new", "throw", "else", "case", "yield", "await", "assert", "instanceof"]);

/**
 * Where the first declaration of `name` in `text` is, as `[from, to)`: the name after a type or
 * a declaring keyword (`Path name(`, `class name`, `int name =`), outside comments and strings,
 * and not after a `.`; null when there is none.
 */
export function declarationOf(text: string, name: string): [number, number] | null {
  if (!/^[\p{L}_$][\p{L}\p{N}_$]*$/u.test(name)) return null;
  const code = blankOut(text);
  const word = new RegExp(`(?<![\\p{L}\\p{N}_$])${escape(name)}(?![\\p{L}\\p{N}_$])`, "gu");
  for (const match of code.matchAll(word)) {
    const at = match.index;
    const before = code.slice(Math.max(0, at - 200), at).trimEnd();
    const last = before.at(-1);
    if (last === undefined) continue;
    const declares =
      last === ">" ||
      last === "]" ||
      (/[\p{L}\p{N}_$]/u.test(last) && !NOT_TYPES.has(/[\p{L}\p{N}_$]+$/u.exec(before)?.[0] ?? ""));
    if (!declares) continue;
    const after = code.slice(at + name.length).trimStart()[0];
    // A declaration's name is followed by its parameters, its body, a value or the end.
    if (after !== undefined && !"(<{=;,:)".includes(after) && !/[\p{L}]/u.test(after)) continue;
    return [at, at + name.length];
  }
  return null;
}

function escape(text: string): string {
  return text.replace(/[$]/g, "\\$");
}

/** `text` with its comments and string literals replaced by spaces, offsets kept. */
function blankOut(text: string): string {
  let out = "";
  let at = 0;
  while (at < text.length) {
    const two = text.slice(at, at + 2);
    let end = at;
    if (two === "//") end = indexOr(text, "\n", at, text.length);
    else if (two === "/*") end = indexOr(text, "*/", at + 2, text.length - 2) + 2;
    else if (text[at] === '"' || text[at] === "'") {
      const quote = text[at]!;
      end = at + 1;
      while (end < text.length && text[end] !== quote && text[end] !== "\n") end += text[end] === "\\" ? 2 : 1;
      end = Math.min(end + 1, text.length);
    }
    if (end > at) {
      out += text.slice(at, end).replace(/[^\n]/g, " ");
      at = end;
    } else {
      out += text[at];
      at += 1;
    }
  }
  return out;
}

function indexOr(text: string, search: string, from: number, otherwise: number): number {
  const found = text.indexOf(search, from);
  return found < 0 ? otherwise : found;
}
