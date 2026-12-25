// Files of the project named in what is said: where in a text they are, and what is written
// for a file dropped on it.

export interface Place {
  /** As written, without the line: `src/a.rs`, `a.rs` or a whole path. */
  name: string;
  /** Counted from 1. */
  line?: number;
}

/** The file (and line) `text` names as a whole, as `src/a.rs:12-20` or `a.rs#L12` do. */
export function placeIn(text: string): Place | null {
  const found = /^(.*?)(?:(?::|#L)(\d+)(?:(?:[-:]|-L)\d+)?)?$/.exec(text.trim());
  const name = found?.[1] ?? "";
  // A name has an ending or folders, and is no address, call or option.
  if (!/[./\\]/.test(name) || /^[a-z][a-z0-9+.-]*:\/\//i.test(name) || /[<>|"*?(){}\n]/.test(name) || !/[\p{L}\p{N}]/u.test(name)) return null;
  return found?.[2] ? { name, line: Number(found[2]) } : { name };
}

export interface Part {
  text: string;
  place?: Place;
}

// `@file:` with its path, or a path with folders and an ending among other words.
const NAMED = /(?<![A-Za-z0-9_.\-/@])@file[:：]([^\s，。、；：！？（）【】「」『』]+)|(?<![\w/.\\-])(?:\.{0,2}\/)?(?:[\w.@+-]+\/)+[\w.@+-]*\w\.\w+(?:(?::|#L)\d+(?:-L?\d+)?)?/g;

/** `text` in parts, those that may name a file with the place they name. */
export function partsOf(text: string): Part[] {
  const parts: Part[] = [];
  let at = 0;
  for (const match of text.matchAll(NAMED)) {
    let whole = match[0];
    let named = whole;
    if (match[1] !== undefined) {
      named = match[1].replace(/[,.;:!?)\]]+$/, "");
      whole = whole.slice(0, whole.length - (match[1].length - named.length));
    }
    const place = placeIn(named) ?? (match[1] !== undefined && named ? { name: named } : null);
    if (!place) continue;
    if (match.index > at) parts.push({ text: text.slice(at, match.index) });
    parts.push({ text: whole, place });
    at = match.index + whole.length;
  }
  if (at < text.length) parts.push({ text: text.slice(at) });
  return parts;
}

/** `path` as seen from `root`, with `/` between folders; null when it is not in it. */
export function within(root: string, path: string): string | null {
  const [base, whole] = [root, path].map((p) => p.replaceAll("\\", "/").replace(/\/+$/, "")) as [string, string];
  if (whole === base) return "";
  return whole.startsWith(`${base}/`) ? whole.slice(base.length + 1) : null;
}

/** How a question mentions `path`; one a mention's argument cannot hold follows a space. */
export function mentionOf(kind: "file" | "folder", path: string): string {
  return /[\s，。、；：！？（）【】「」『』]|[,.;:!?)\]]$/.test(path) ? `@${kind} ${path}` : `@${kind}:${path}`;
}

/** `text` with `piece` as a word of its own in place of `from`–`to`, and where the cursor goes. */
export function inserted(text: string, piece: string, from: number, to: number): { text: string; at: number } {
  const [before, after] = [text.slice(0, from), text.slice(to)];
  const word = `${before && !/\s$/.test(before) ? " " : ""}${piece}${/^\s/.test(after) ? "" : " "}`;
  return { text: before + word + after, at: before.length + word.length };
}
