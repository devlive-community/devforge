// What the viewer knows about bytes, kept free of the page so it can be tested.

export const PER_ROW = 16;

const pad = (text, length) => text.padStart(length, "0");

export const hex = (byte) => pad(byte.toString(16).toUpperCase(), 2);

/** How an offset is written, as wide as the largest one of a file of `size` bytes needs. */
export const offsetText = (offset, size) => pad(offset.toString(16).toUpperCase(), Math.max(8, Math.max(0, size - 1).toString(16).length));

/** What stands for `byte` in the text column. */
export const printable = (byte) => (byte >= 0x20 && byte < 0x7f ? String.fromCharCode(byte) : "·");

/** An offset as typed, `0x1F` or `1Fh` or a decimal number; null when it is none. */
export function parseOffset(text) {
  const typed = text.trim().replace(/[_\s]/g, "");
  const digits = /^0x([0-9a-f]+)$/i.exec(typed)?.[1] ?? /^([0-9a-f]+)h$/i.exec(typed)?.[1];
  const value = digits ? parseInt(digits, 16) : /^\d+$/.test(typed) ? parseInt(typed, 10) : NaN;
  return Number.isSafeInteger(value) ? value : null;
}

/** The bytes to look for: pairs of hexadecimal digits, or the UTF-8 of a text. Null when it is neither. */
export function pattern(text, asHex) {
  if (!asHex) return text ? new TextEncoder().encode(text) : null;
  const digits = text.replace(/0x|[\s,]/gi, "");
  if (!digits || digits.length % 2 || /[^0-9a-f]/i.test(digits)) return null;
  return Uint8Array.from(digits.match(/../g), (pair) => parseInt(pair, 16));
}

/** Where `wanted` is in `bytes`: the first place from `from` on, or -1. */
export function indexOf(bytes, wanted, from = 0) {
  const last = bytes.length - wanted.length;
  for (let at = bytes.indexOf(wanted[0], from); at >= 0 && at <= last; at = bytes.indexOf(wanted[0], at + 1)) {
    let same = 1;
    while (same < wanted.length && bytes[at + same] === wanted[same]) same += 1;
    if (same === wanted.length) return at;
  }
  return -1;
}

/** The last place of `wanted` in `bytes`, or -1. */
export function lastIndexOf(bytes, wanted) {
  for (let at = bytes.lastIndexOf(wanted[0], bytes.length - wanted.length); at >= 0; at = at > 0 ? bytes.lastIndexOf(wanted[0], at - 1) : -1) {
    if (wanted.every((byte, index) => bytes[at + index] === byte)) return at;
  }
  return -1;
}

const PART = 512 * 1024;

/**
 * The offset of the next `wanted` after `from` (or before it), going round at the end; -1 when
 * there is none. `read(from, length)` gives the bytes; `step(share)` hears how far it is and
 * ends the search by returning false, which gives null.
 */
export async function search({ size, wanted, from, back, read, step }) {
  const over = wanted.length - 1;
  if (wanted.length > size) return -1;
  // Every place a match can start at, in the order they are looked at: [from, to).
  const starts = size - over;
  const at = Math.max(0, Math.min(from, starts));
  const spans = back ? [[0, at], [at, starts]] : [[Math.min(at + 1, starts), starts], [0, Math.min(at + 1, starts)]];
  let done = 0;
  for (const [low, high] of spans) {
    for (let left = high - low; left > 0; ) {
      const many = Math.min(PART, left);
      const begin = back ? low + left - many : high - left;
      const bytes = await read(begin, many + over);
      const found = back ? lastIndexOf(bytes, wanted) : indexOf(bytes, wanted);
      if (found >= 0) return begin + found;
      left -= many;
      done += many;
      if (step(done / starts) === false) return null;
    }
  }
  return -1;
}

/** What the bytes at the cursor say as numbers and as a character: `[name, value]`. */
export function values(bytes, little) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const when = (length, read) => (bytes.length >= length ? String(read()) : "—");
  const float = (value) => (Number.isFinite(value) ? Number(value.toPrecision(9)) : value);
  return [
    ["int8", when(1, () => view.getInt8(0))],
    ["uint8", when(1, () => view.getUint8(0))],
    ["int16", when(2, () => view.getInt16(0, little))],
    ["uint16", when(2, () => view.getUint16(0, little))],
    ["int32", when(4, () => view.getInt32(0, little))],
    ["uint32", when(4, () => view.getUint32(0, little))],
    ["int64", when(8, () => view.getBigInt64(0, little))],
    ["uint64", when(8, () => view.getBigUint64(0, little))],
    ["float32", when(4, () => float(view.getFloat32(0, little)))],
    ["float64", when(8, () => view.getFloat64(0, little))],
    ["UTF-8", character(bytes)],
  ];
}

/** The character that starts at the first byte, with its code point. */
export function character(bytes) {
  const first = bytes[0];
  if (first === undefined) return "—";
  const length = first < 0x80 ? 1 : first >= 0xf0 ? 4 : first >= 0xe0 ? 3 : first >= 0xc0 ? 2 : 0;
  if (!length || bytes.length < length) return "—";
  try {
    const text = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(bytes.subarray(0, length));
    const code = `U+${pad(text.codePointAt(0).toString(16).toUpperCase(), 4)}`;
    return /[\p{C}\p{Z}]/u.test(text) ? code : `${text} ${code}`;
  } catch {
    return "—";
  }
}

export const asHex = (bytes) => Array.from(bytes, hex).join(" ");
export const asText = (bytes) => new TextDecoder().decode(bytes);

/**
 * How a scroll position stands for a row. Browsers draw only so tall a box, so in a large file
 * one step of the scroll bar is many rows.
 */
export function scale(rows, rowHeight, viewHeight, tallest = 8_000_000) {
  const full = rows * rowHeight;
  const height = Math.min(full, tallest);
  const most = Math.max(0, rows - Math.floor(viewHeight / rowHeight));
  const room = Math.max(1, height - viewHeight);
  const scaled = full > tallest;
  return {
    height,
    most,
    scaled,
    rowAt: (top) => Math.max(0, Math.min(most, scaled ? Math.round((top / room) * most) : Math.floor(top / rowHeight))),
    topOf: (row) => (scaled ? (Math.min(row, most) / Math.max(1, most)) * room : row * rowHeight),
  };
}
