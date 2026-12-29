// Makes ZIP files for the tests.
import { deflateRawSync } from "node:zlib";

/** The bytes of a ZIP file with `parts` by their names. */
export function zip(parts) {
  const [files, list] = [[], []];
  let at = 0;
  for (const [path, text] of Object.entries(parts)) {
    const [own, data] = [Buffer.from(path), deflateRawSync(Buffer.from(text))];
    const head = Buffer.alloc(30);
    head.writeUInt32LE(0x04034b50, 0);
    head.writeUInt16LE(8, 8);
    head.writeUInt16LE(own.length, 26);
    const entry = Buffer.alloc(46);
    entry.writeUInt32LE(0x02014b50, 0);
    entry.writeUInt16LE(8, 10);
    entry.writeUInt32LE(data.length, 20);
    entry.writeUInt16LE(own.length, 28);
    entry.writeUInt32LE(at, 42);
    files.push(head, own, data);
    list.push(entry, own);
    at += 30 + own.length + data.length;
  }
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(Object.keys(parts).length, 10);
  end.writeUInt32LE(Buffer.concat(list).length, 12);
  end.writeUInt32LE(at, 16);
  return Buffer.concat([...files, ...list, end]);
}

/** A file with `parts`, as the host gives it. */
export const zipped = (parts, name = "a.docx") => fileOf(zip(parts), name);

export const fileOf = (bytes, name) => ({ name, path: name, size: bytes.length, bytes: async (from, length) => new Uint8Array(bytes.subarray(from, from + length)) });

/** Relations as `{id: [type, target, outside?]}`. */
export const rels = (all) => `<Relationships>${Object.entries(all).map(([id, [type, target, outside]]) => `<Relationship Id="${id}" Type="x/${type}" Target="${target}"${outside ? ' TargetMode="External"' : ""}/>`).join("")}</Relationships>`;
