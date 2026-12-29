// The characters of a font as a list to walk through and search.

/** How many characters `ranges` hold. */
export const countOf = (ranges) => ranges.reduce((sum, [first, last]) => sum + last - first + 1, 0);

/** The character at `index` of the list. */
export function characterAt(ranges, index) {
  let left = index;
  for (const [first, last] of ranges) {
    if (left <= last - first) return first + left;
    left -= last - first + 1;
  }
  return undefined;
}

/** Where `code` is in the list, or -1. */
export function indexOf(ranges, code) {
  let before = 0;
  for (const [first, last] of ranges) {
    if (code < first) return -1;
    if (code <= last) return before + code - first;
    before += last - first + 1;
  }
  return -1;
}

/** The character a user looks for: itself, or its number as `U+4E2D`, `\u4e2d` or `4e2d`. */
export function wanted(text) {
  const typed = text.trim();
  if ([...typed].length === 1) return typed.codePointAt(0);
  const digits = /^(?:U\+|0x|\\u\{?|&#x)?([0-9a-f]{2,6})[};]?$/i.exec(typed)?.[1];
  const code = digits ? Number.parseInt(digits, 16) : NaN;
  return code <= 0x10ffff ? code : undefined;
}

export const numberOf = (code) => `U+${code.toString(16).toUpperCase().padStart(4, "0")}`;
