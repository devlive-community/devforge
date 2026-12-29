// The mention being typed in a composer, and what could stand there.

export interface Typed {
  /** Where its `@` is. */
  from: number;
  /** Where the cursor is, up to which it is replaced. */
  to: number;
  /** The mention named before a colon (`file` of `@file:src`), if one is. */
  mention: string | null;
  query: string;
}

export interface Candidate {
  /** `mention` is a kind of mention, the others what one names. */
  kind: "mention" | "file" | "folder" | "symbol" | "resource";
  label: string;
  detail: string;
  /** What stands in the text once it is chosen. */
  text: string;
  /** Whether more is to be typed after it. */
  open: boolean;
}

/** The mention the cursor stands at the end of, as `mentionsOf` would read it. */
export function typedAt(text: string, cursor: number): Typed | null {
  const before = text.slice(0, cursor);
  const match = /(?<![A-Za-z0-9_.\-/@])@(?:([a-z][a-z0-9-]*)[:：])?([^\s@:：，。、；！？（）【】「」『』]*)$/.exec(before);
  if (!match) return null;
  return { from: match.index, to: cursor, mention: match[1] ?? null, query: match[2] ?? "" };
}

/** `text` with `candidate` in the place of what was typed, and where the cursor goes. */
export function chosen(text: string, typed: Typed, candidate: Candidate): { text: string; at: number } {
  const rest = text.slice(typed.to);
  const piece = candidate.open || /^\s/.test(rest) ? candidate.text : `${candidate.text} `;
  return { text: text.slice(0, typed.from) + piece + rest, at: typed.from + piece.length };
}

/** Whether what was typed is `candidate` already, so that Enter sends the text. */
export function isWhole(text: string, typed: Typed, candidate: Candidate): boolean {
  return !candidate.open && text.slice(typed.from, typed.to) === candidate.text;
}
