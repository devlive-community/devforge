// What a font file says of itself: its names, its measures, the characters it has and the axes it
// varies along. TrueType and OpenType files, and those as WOFF. Of WOFF2 only the kind is known.

const MOST_NAMES = 2000;

const tagAt = (view, at) => String.fromCharCode(...[0, 1, 2, 3].map((i) => view.getUint8(at + i)));

async function inflated(bytes, length) {
  const stream = new Blob([bytes]).stream().pipeThrough(new DecompressionStream("deflate"));
  const out = new Uint8Array(await new Response(stream).arrayBuffer());
  if (out.length !== length) throw new Error("length");
  return out;
}

/** The tables of the font, each by its name as a function that gives its bytes. */
function tablesOf(bytes) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const kind = tagAt(view, 0);
  const tables = new Map();
  if (kind === "wOF2") return { format: "WOFF2", tables };
  const count = view.getUint16(kind === "wOFF" ? 12 : 4);
  if (kind === "wOFF") {
    for (let i = 0; i < count; i += 1) {
      const at = 44 + i * 20;
      const [from, packed, length] = [4, 8, 12].map((o) => view.getUint32(at + o));
      const part = bytes.subarray(from, from + packed);
      tables.set(tagAt(view, at), async () => (packed < length ? inflated(part, length) : part));
    }
    return { format: "WOFF", tables };
  }
  if (kind !== "OTTO" && kind !== "true" && view.getUint32(0) !== 0x00010000) return null;
  for (let i = 0; i < count; i += 1) {
    const at = 12 + i * 16;
    const [from, length] = [8, 12].map((o) => view.getUint32(at + o));
    tables.set(tagAt(view, at), async () => bytes.subarray(from, from + length));
  }
  return { format: kind === "OTTO" ? "OpenType" : "TrueType", tables };
}

/** The names by their number, in English where there are several. */
export function namesOf(table) {
  const view = new DataView(table.buffer, table.byteOffset, table.byteLength);
  const count = Math.min(view.getUint16(2), MOST_NAMES);
  const strings = view.getUint16(4);
  const found = new Map();
  for (let i = 0; i < count; i += 1) {
    const [platform, encoding, language, id, length, offset] = [0, 2, 4, 6, 8, 10].map((o) => view.getUint16(6 + i * 12 + o));
    const bytes = table.subarray(strings + offset, strings + offset + length);
    const windows = platform === 3 || platform === 0;
    if (!windows && (platform !== 1 || encoding !== 0)) continue;
    const text = new TextDecoder(windows ? "utf-16be" : "macintosh").decode(bytes).trim();
    const worth = platform === 3 && language === 0x409 ? 3 : platform === 0 ? 2 : language === 0 ? 1 : 0;
    if (text && worth >= (found.get(id)?.worth ?? -1)) found.set(id, { text, worth });
  }
  return new Map([...found].map(([id, { text }]) => [id, text]));
}

/** The characters the font has, as ranges `[first, last]` in order. */
export function rangesOf(table) {
  const view = new DataView(table.buffer, table.byteOffset, table.byteLength);
  const count = view.getUint16(2);
  let best = null;
  for (let i = 0; i < count; i += 1) {
    const at = 4 + i * 8;
    const [platform, encoding, offset] = [view.getUint16(at), view.getUint16(at + 2), view.getUint32(at + 4)];
    const format = view.getUint16(offset);
    // Those of all of Unicode before those of its first plane, and symbols last.
    const worth = format === 12 ? 3 : format !== 4 && format !== 6 ? -1 : platform === 3 && encoding === 0 ? 1 : platform === 1 ? 0 : 2;
    if (worth > (best?.worth ?? -1)) best = { worth, offset, format };
  }
  if (!best) return [];
  const { offset, format } = best;
  const found = [];
  const add = (first, last) => {
    const before = found.at(-1);
    if (before && before[1] + 1 === first) before[1] = last;
    else found.push([first, last]);
  };
  if (format === 12) {
    const groups = view.getUint32(offset + 12);
    for (let i = 0; i < groups; i += 1) {
      const at = offset + 16 + i * 12;
      const [first, last, glyph] = [0, 4, 8].map((o) => view.getUint32(at + o));
      if (last >= first && last <= 0x10ffff) add(glyph === 0 ? first + 1 : first, last);
    }
  } else if (format === 6) {
    const [first, length] = [view.getUint16(offset + 6), view.getUint16(offset + 8)];
    for (let i = 0; i < length; i += 1) if (view.getUint16(offset + 10 + i * 2)) add(first + i, first + i);
  } else {
    const segments = view.getUint16(offset + 6) / 2;
    const [ends, starts, deltas, places] = [14, 16, 16, 16].map((o, i) => offset + o + i * segments * 2);
    for (let i = 0; i < segments; i += 1) {
      const [last, first] = [view.getUint16(ends + i * 2), view.getUint16(starts + i * 2)];
      const [delta, place] = [view.getUint16(deltas + i * 2), view.getUint16(places + i * 2)];
      for (let code = first; code <= last && code !== 0xffff; code += 1) {
        const at = places + i * 2 + place + (code - first) * 2;
        const glyph = place === 0 ? (code + delta) & 0xffff : at + 1 < table.length ? view.getUint16(at) : 0;
        if (glyph) add(code, code);
      }
    }
  }
  return found.filter(([first, last]) => first <= last).sort((a, b) => a[0] - b[0]);
}

/** What the font can vary in: `{tag, name, min, value, max}`. */
function axesOf(table, names) {
  const view = new DataView(table.buffer, table.byteOffset, table.byteLength);
  const [offset, count, size] = [view.getUint16(4), view.getUint16(8), view.getUint16(10)];
  return Array.from({ length: count }, (_, i) => {
    const at = offset + i * size;
    const [min, value, max] = [4, 8, 12].map((o) => view.getInt32(at + o) / 65536);
    const tag = tagAt(view, at);
    return { tag, name: names.get(view.getUint16(at + 18)) ?? tag, min, value, max };
  }).filter((axis) => axis.max > axis.min);
}

/** What the file says, or null when it is no font. `ranges` is null when they cannot be read. */
export async function readFont(bytes) {
  if (bytes.length < 12) return null;
  const font = tablesOf(bytes);
  if (!font) return null;
  const { format, tables } = font;
  if (format === "WOFF2") return { format, names: new Map(), ranges: null, axes: [] };
  const table = async (tag) => (tables.has(tag) ? tables.get(tag)() : null);
  const [name, cmap, maxp, head, fvar] = await Promise.all(["name", "cmap", "maxp", "head", "fvar"].map(table));
  const number = (part, at) => (part && part.length >= at + 2 ? (part[at] << 8) | part[at + 1] : undefined);
  const names = name ? namesOf(name) : new Map();
  return {
    format,
    names,
    ranges: cmap ? rangesOf(cmap) : [],
    axes: fvar ? axesOf(fvar, names) : [],
    glyphs: number(maxp, 4),
    units: number(head, 18),
  };
}
