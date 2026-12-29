// Reads the parts of a ZIP file, which Office documents are, without reading all of it.

/** The most bytes of one part once it is unpacked. */
const MOST = 128 * 1024 * 1024;
const PART = 1024 * 1024;

/** An error with a `code` the viewer has words for. */
export const told = (code) => Object.assign(new Error(code), { code });

async function read(file, from, length) {
  const bytes = new Uint8Array(length);
  for (let at = 0; at < length; ) {
    const part = await file.bytes(from + at, Math.min(PART, length - at));
    if (!part.length) throw told("damaged");
    bytes.set(part, at);
    at += part.length;
  }
  return bytes;
}

const view = (bytes) => new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);

async function unpacked(bytes) {
  const reader = new Blob([bytes]).stream().pipeThrough(new DecompressionStream("deflate-raw")).getReader();
  const parts = [];
  let length = 0;
  for (;;) {
    let next;
    try {
      next = await reader.read();
    } catch {
      throw told("damaged");
    }
    if (next.done) break;
    length += next.value.length;
    // A small file may unpack to any size.
    if (length > MOST) {
      void reader.cancel();
      throw told("large");
    }
    parts.push(next.value);
  }
  const all = new Uint8Array(length);
  let at = 0;
  for (const part of parts) {
    all.set(part, at);
    at += part.length;
  }
  return all;
}

/**
 * The parts of `file`: `has(name)`, `bytes(name)` and `text(name)`, null for one it lacks. Names
 * are compared as they are written.
 */
export async function openZip(file) {
  const tail = await read(file, Math.max(0, file.size - 65_557), Math.min(file.size, 65_557));
  // Documents with a password, and those of the formats before 2007, are of another kind.
  if (file.size >= 8 && view(await read(file, 0, 8)).getUint32(0) === 0xd0cf11e0) throw told("locked");
  const end = view(tail);
  let at = tail.length - 22;
  while (at >= 0 && end.getUint32(at, true) !== 0x06054b50) at -= 1;
  if (at < 0) throw told("damaged");
  const [count, size, start] = [end.getUint16(at + 10, true), end.getUint32(at + 12, true), end.getUint32(at + 16, true)];
  if (start + size > file.size) throw told("damaged");
  const list = await read(file, start, size);
  const about = view(list);
  const parts = new Map();
  const names = new TextDecoder();
  for (let i = 0, p = 0; i < count && p + 46 <= list.length; i += 1) {
    const [name, extra, comment] = [about.getUint16(p + 28, true), about.getUint16(p + 30, true), about.getUint16(p + 32, true)];
    parts.set(names.decode(list.subarray(p + 46, p + 46 + name)), {
      method: about.getUint16(p + 10, true), packed: about.getUint32(p + 20, true), from: about.getUint32(p + 42, true),
    });
    p += 46 + name + extra + comment;
  }
  const bytes = async (name) => {
    const part = parts.get(name);
    if (!part) return null;
    if (part.packed > MOST) throw told("large");
    if (part.from + 30 > file.size) throw told("damaged");
    const head = view(await read(file, part.from, 30));
    const from = part.from + 30 + head.getUint16(26, true) + head.getUint16(28, true);
    if (from + part.packed > file.size) throw told("damaged");
    const packed = await read(file, from, part.packed);
    if (part.method === 0) return packed;
    if (part.method === 8) return unpacked(packed);
    throw told("damaged");
  };
  return {
    has: (name) => parts.has(name),
    bytes,
    async text(name) {
      const found = await bytes(name);
      return found && new TextDecoder(found[0] === 0xff && found[1] === 0xfe ? "utf-16le" : "utf-8").decode(found);
    },
  };
}
