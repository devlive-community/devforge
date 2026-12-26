// Where Vim's motions and text objects lead in a text: positions in, positions out.

export const lineStart = (t, i) => (i <= 0 ? 0 : t.lastIndexOf("\n", i - 1) + 1);
export const lineEnd = (t, i) => {
  const end = t.indexOf("\n", i);
  return end < 0 ? t.length : end;
};
/** The first place of the line at `i` that is not blank. */
export const firstWord = (t, i) => {
  let at = lineStart(t, i);
  while (t[at] === " " || t[at] === "\t") at += 1;
  return at;
};
/** The place after the character at `i`. */
export const after = (t, i) => Math.min(t.length, i + (t.codePointAt(i) > 0xffff ? 2 : 1));
export const before = (t, i) => {
  if (i <= 0) return 0;
  const low = t.charCodeAt(i - 1);
  return i > 1 && low >= 0xdc00 && low <= 0xdfff ? i - 2 : i - 1;
};
/** `i`, or the last character of its line when it is after that. */
export const onCharacter = (t, i) => {
  const at = Math.max(0, Math.min(i, t.length));
  return at > lineStart(t, at) && at === lineEnd(t, at) ? before(t, at) : at;
};
export const lineOf = (t, i) => {
  let line = 0;
  for (let at = t.indexOf("\n"); at >= 0 && at < i; at = t.indexOf("\n", at + 1)) line += 1;
  return line;
};
/** Where line `n`, from 0, begins; the last one's when there are fewer. */
export const lineAt = (t, n) => {
  let at = 0;
  for (; n > 0; n -= 1) {
    const end = t.indexOf("\n", at);
    if (end < 0) break;
    at = end + 1;
  }
  return at;
};

const WORD = /[\p{L}\p{N}_]/u;
const kind = (t, i, big) => {
  if (i >= t.length || /\s/.test(t[i])) return 0;
  return big || WORD.test(String.fromCodePoint(t.codePointAt(i))) ? 1 : 2;
};

export function wordForward(t, i, big) {
  const from = kind(t, i, big);
  if (from) while (i < t.length && kind(t, i, big) === from) i = after(t, i);
  while (i < t.length && !kind(t, i, big)) {
    if (t[i] === "\n" && t[i + 1] === "\n") return i + 1;
    i += 1;
  }
  return i;
}

export function wordEnd(t, i, big) {
  i = after(t, i);
  while (i < t.length && !kind(t, i, big)) i += 1;
  const from = kind(t, i, big);
  while (i < t.length && kind(t, after(t, i), big) === from) i = after(t, i);
  return Math.min(i, Math.max(0, t.length - 1));
}

export function wordBack(t, i, big) {
  i = before(t, i);
  while (i > 0 && !kind(t, i, big)) {
    if (t[i] === "\n" && t[i - 1] === "\n") return i;
    i -= 1;
  }
  const from = kind(t, i, big);
  while (i > 0 && kind(t, before(t, i), big) === from) i = before(t, i);
  return i;
}

export function wordEndBack(t, i, big) {
  const from = kind(t, i, big);
  if (from) while (i > 0 && kind(t, i, big) === from) i = before(t, i);
  else i = before(t, i);
  while (i > 0 && !kind(t, i, big)) i -= 1;
  return i;
}

const blankLine = (t, start) => lineEnd(t, start) === start;

export function paragraphForward(t, i) {
  let at = lineStart(t, i);
  let seen = !blankLine(t, at);
  while (lineEnd(t, at) < t.length) {
    at = lineEnd(t, at) + 1;
    if (!blankLine(t, at)) seen = true;
    else if (seen) return at;
  }
  return t.length;
}

export function paragraphBack(t, i) {
  let at = lineStart(t, i);
  let seen = !blankLine(t, at);
  while (at > 0) {
    at = lineStart(t, at - 1);
    if (!blankLine(t, at)) seen = true;
    else if (seen) return at;
  }
  return 0;
}

const PAIRS = { "(": ")", "[": "]", "{": "}", "<": ">" };
const OPENS = { ")": "(", "]": "[", "}": "{", ">": "<" };

/** The bracket that ends the one at `i`, or began it; -1 when there is none. */
export function partner(t, i) {
  const sign = t[i];
  const forward = sign in PAIRS;
  const other = forward ? PAIRS[sign] : OPENS[sign];
  if (!other) return -1;
  let depth = 0;
  for (let at = i; at >= 0 && at < t.length; at += forward ? 1 : -1) {
    if (t[at] === sign) depth += 1;
    else if (t[at] === other && (depth -= 1) === 0) return at;
  }
  return -1;
}

/** `count` times `sign` on the line, to it or `till` before it. */
export function find(t, i, sign, forward, till, count, again) {
  const [start, end] = [lineStart(t, i), lineEnd(t, i)];
  let at = i;
  // Repeating `t` would stay before the same character.
  if (again && till) at += forward ? 1 : -1;
  for (; count > 0; count -= 1) {
    at = forward ? t.indexOf(sign, at + 1) : at > start ? t.lastIndexOf(sign, at - 1) : -1;
    if (at < start || at >= end) return -1;
  }
  return till ? (forward ? before(t, at) : at + sign.length) : at;
}

function word(t, i, around, big) {
  const [start, end] = [lineStart(t, i), lineEnd(t, i)];
  const here = kind(t, i, big);
  let [from, to] = [i, i];
  while (from > start && kind(t, before(t, from), big) === here) from = before(t, from);
  while (to < end && kind(t, to, big) === here) to = after(t, to);
  if (!around) return { from, to };
  if (!here) {
    const next = kind(t, to, big);
    while (to < end && kind(t, to, big) === next) to = after(t, to);
    return { from, to };
  }
  const word = to;
  while (to < end && !kind(t, to, big)) to += 1;
  if (to === word) while (from > start && !kind(t, from - 1, big)) from -= 1;
  return { from, to };
}

function quoted(t, i, around, sign) {
  const [start, end] = [lineStart(t, i), lineEnd(t, i)];
  const found = [];
  for (let at = start; at < end; at += 1) {
    if (t[at] === "\\") at += 1;
    else if (t[at] === sign) found.push(at);
  }
  for (let n = 0; n + 1 < found.length; n += 2) {
    const [open, close] = [found[n], found[n + 1]];
    if (close < i) continue;
    if (!around) return { from: open + 1, to: close };
    let to = close + 1;
    while (t[to] === " " || t[to] === "\t") to += 1;
    return { from: open, to };
  }
  return null;
}

function bracketed(t, i, around, sign, count) {
  const [open, close] = [sign, PAIRS[sign]];
  let at = i;
  for (; count > 0; count -= 1) {
    let depth = 0;
    if (t[at] === close && at === i) at -= 1;
    while (at >= 0 && !(t[at] === open && depth === 0)) {
      if (t[at] === close) depth += 1;
      else if (t[at] === open) depth -= 1;
      at -= 1;
    }
    if (at < 0) return null;
    if (count > 1) at -= 1;
  }
  const end = partner(t, at);
  if (end < 0) return null;
  if (around) return { from: at, to: end + 1 };
  // Whole lines between the brackets stay whole lines.
  const lines = t[at + 1] === "\n" && t.slice(lineStart(t, end), end).trim() === "" && lineStart(t, end) > at + 2;
  return lines ? { from: at + 2, to: lineStart(t, end) - 1, linewise: true } : { from: at + 1, to: end };
}

function tag(t, i, around) {
  const open = [];
  let best = null;
  for (const found of t.matchAll(/<(\/?)([\w:.-]+)(?:"[^"]*"|'[^']*'|[^>"'])*?(\/?)>/g)) {
    const end = found.index + found[0].length;
    if (found[3]) continue;
    if (!found[1]) {
      open.push({ name: found[2], start: found.index, end });
      continue;
    }
    const at = open.findLastIndex((one) => one.name === found[2]);
    if (at < 0) continue;
    const { start, end: inner } = open[at];
    open.length = at;
    if (start <= i && i < end && (!best || start > best.start)) best = { start, inner, close: found.index, end };
  }
  if (!best) return null;
  return around ? { from: best.start, to: best.end } : { from: best.inner, to: best.close };
}

function paragraph(t, i, around) {
  let from = lineStart(t, i);
  const blank = blankLine(t, from);
  while (from > 0 && blankLine(t, lineStart(t, from - 1)) === blank) from = lineStart(t, from - 1);
  let to = lineEnd(t, i);
  const more = (same) => {
    while (to < t.length && blankLine(t, to + 1) === same) to = lineEnd(t, to + 1);
  };
  more(blank);
  if (around) more(!blank);
  return { from, to, linewise: true };
}

/** What the text object `name` (`w`, `"`, `(` …) is at `i`: `{from, to, linewise?}` or null. */
export function textObject(t, i, name, around, count = 1) {
  switch (name) {
    case "w":
    case "W":
      return word(t, i, around, name === "W");
    case '"':
    case "'":
    case "`":
      return quoted(t, i, around, name);
    case "b":
      return bracketed(t, i, around, "(", count);
    case "B":
      return bracketed(t, i, around, "{", count);
    case "t":
      return tag(t, i, around);
    case "p":
      return paragraph(t, i, around);
    default: {
      const open = name in PAIRS ? name : OPENS[name];
      return open ? bracketed(t, i, around, open, count) : null;
    }
  }
}
