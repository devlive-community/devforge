// A font made here, so that no font file has to be kept: TrueType, with one square for each
// character given.

const words = (...values: number[]) => Buffer.concat(values.map((value) => { const two = Buffer.alloc(2); two.writeUInt16BE(value & 0xffff); return two; }));
const long = (value: number) => { const four = Buffer.alloc(4); four.writeUInt32BE(value >>> 0); return four; };

const sum = (table: Buffer) => {
  const padded = Buffer.concat([table, Buffer.alloc((4 - (table.length % 4)) % 4)]);
  let total = 0;
  for (let at = 0; at < padded.length; at += 4) total = (total + padded.readUInt32BE(at)) >>> 0;
  return total;
};

/** A font named `family` with `characters`, all of the first plane. */
export function fontOf(family: string, characters: string): Buffer {
  const codes = [...new Set(characters)].map((one) => one.codePointAt(0) ?? 0).sort((a, b) => a - b);
  const glyphs = codes.length + 1;
  const box = [100, 0, 600, 700];
  // One outline of four corners, each given as two bytes.
  const glyph = Buffer.concat([words(1, ...box, 3, 0), Buffer.from([1, 1, 1, 1]), words(100, 500, 0, -500), words(0, 0, 700, 0)]);
  const names = [[1, family], [2, "Regular"], [4, family], [5, "Version 1.0"], [6, family.replaceAll(" ", "")]] as const;
  const texts = names.map(([, text]) => Buffer.from(text, "utf16le").swap16());
  let at = 0;
  const records = names.map(([id], i) => {
    const record = words(3, 1, 0x409, id, texts[i]?.length ?? 0, at);
    at += texts[i]?.length ?? 0;
    return record;
  });
  const segments = codes.length + 1;
  const ends = [...codes, 0xffff];
  const deltas = [...codes.map((code, i) => i + 1 - code), 1];
  const half = Math.floor(Math.log2(segments));
  const range = 2 * 2 ** half;
  const cmap = Buffer.concat([words(4, 16 + segments * 8, 0, segments * 2, range, half, segments * 2 - range), words(...ends), words(0), words(...ends), words(...deltas), words(...ends.map(() => 0))]);
  const tables: [string, Buffer][] = [
    ["OS/2", Buffer.concat([words(4, 600, 400, 5, 0, 650, 700, 0, 140, 650, 700, 0, 480, 49, 258, 0), Buffer.alloc(10), Buffer.alloc(16), Buffer.from("TEST"), words(0x40, codes[0] ?? 0, codes.at(-1) ?? 0, 800, -200, 90, 800, 200), Buffer.alloc(8), words(500, 700, 0, 32, 1)])],
    ["cmap", Buffer.concat([words(0, 1, 3, 1), long(12), cmap])],
    ["glyf", Buffer.concat(Array.from({ length: glyphs }, () => glyph))],
    ["head", Buffer.concat([long(0x10000), long(0x10000), long(0), long(0x5f0f3cf5), words(3, 1000), Buffer.alloc(16), words(...box, 0, 8, 2, 1, 0)])],
    ["hhea", Buffer.concat([long(0x10000), words(800, -200, 0, 700, 0, 0, 600, 1, 0, 0, 0, 0, 0, 0, 0, glyphs)])],
    ["hmtx", Buffer.concat(Array.from({ length: glyphs }, () => words(700, 100)))],
    ["loca", Buffer.concat(Array.from({ length: glyphs + 1 }, (_, i) => long(i * glyph.length)))],
    ["maxp", Buffer.concat([long(0x10000), words(glyphs, 4, 1, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0)])],
    ["name", Buffer.concat([words(0, names.length, 6 + names.length * 12), ...records, ...texts])],
    ["post", Buffer.concat([long(0x30000), Buffer.alloc(28)])],
  ];
  const power = Math.floor(Math.log2(tables.length));
  const head = Buffer.concat([long(0x10000), words(tables.length, 16 * 2 ** power, power, tables.length * 16 - 16 * 2 ** power)]);
  let from = head.length + tables.length * 16;
  const entries: Buffer[] = [];
  const bodies: Buffer[] = [];
  for (const [tag, table] of tables) {
    entries.push(Buffer.from(tag), long(sum(table)), long(from), long(table.length));
    const padded = Buffer.concat([table, Buffer.alloc((4 - (table.length % 4)) % 4)]);
    bodies.push(padded);
    from += padded.length;
  }
  return Buffer.concat([head, ...entries, ...bodies]);
}
