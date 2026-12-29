// The files of an archive as a tree, as the rows shown of it, and as a text.

/** How many files the text for the AI names. */
const TOLD = 2000;

/** The folders and files of `entries`: `{name, path, size, packed, written, locked, kids, count}`, folders first. */
export function treeOf(entries) {
  const root = folder("", "");
  for (const [path, size, packed, written, locked] of entries) {
    const parts = path.split("/");
    let at = root;
    for (let i = 0; i < parts.length - 1; i += 1) {
      let next = at.folders.get(parts[i]);
      if (!next) at.folders.set(parts[i], (next = folder(parts[i], parts.slice(0, i + 1).join("/"))));
      at = next;
    }
    at.files.push({ name: parts.at(-1), path, size, packed, written, locked, kids: null, count: 1 });
  }
  return summed(root);
}

const folder = (name, path) => ({ name, path, folders: new Map(), files: [] });
const byName = (a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0);

function summed({ name, path, folders, files }) {
  const kids = [...[...folders.values()].map(summed).sort(byName), ...files.sort(byName)];
  const sum = (of) => kids.reduce((all, kid) => all + of(kid), 0);
  return { name, path, kids, size: sum((kid) => kid.size), packed: sum((kid) => kid.packed), count: sum((kid) => kid.count), written: null, locked: false };
}

/**
 * The rows of `tree` with the folders in `open` open: `{node, depth, label}`. Folders with
 * nothing but one folder in them are one row, as Java packages have many.
 */
export function rowsOf(tree, open) {
  const rows = [];
  const add = (kids, depth) => {
    for (const kid of kids) {
      let [node, label] = [kid, kid.name];
      while (node.kids?.length === 1 && node.kids[0].kids) {
        node = node.kids[0];
        label += `/${node.name}`;
      }
      rows.push({ node, depth, label });
      if (node.kids && open.has(node.path)) add(node.kids, depth + 1);
    }
  };
  add(tree.kids, 0);
  return rows;
}

/** The files whose path has every word of `wanted`, whatever the case, as rows. */
export function matching(tree, wanted) {
  const words = wanted.toLowerCase().split(/\s+/).filter(Boolean);
  const rows = [];
  const look = (node) => {
    if (node.kids) node.kids.forEach(look);
    else if (words.every((word) => node.path.toLowerCase().includes(word))) rows.push({ node, depth: 0, label: node.path });
  };
  look(tree);
  return rows;
}

export function sizeOf(bytes) {
  if (bytes < 1024) return `${bytes} B`;
  const at = Math.min(4, Math.floor(Math.log2(bytes) / 10));
  const value = bytes / 1024 ** at;
  return `${value.toFixed(value < 10 ? 1 : 0)} ${["B", "KB", "MB", "GB", "TB"][at]}`;
}

export const timeOf = (written) => {
  if (!written) return "";
  const [year, ...rest] = written;
  const [month, day, hour, minute] = rest.map((n) => String(n).padStart(2, "0"));
  return `${year}-${month}-${day} ${hour}:${minute}`;
};

/** What the AI is told of the archive called `name`; in one language, as it is for the model. */
export function textOf(name, entries) {
  const size = entries.reduce((all, [, bytes]) => all + bytes, 0);
  const lines = entries.slice(0, TOLD).map(([path, bytes, , , locked]) => `${path}\t${bytes}${locked ? "\t(password)" : ""}`);
  if (entries.length > TOLD) lines.push(`(${entries.length - TOLD} more files are left out)`);
  return [`Archive with ${entries.length} files, ${size} bytes unpacked. Read one of them as ${name}!/its/path.`, "path\tbytes", ...lines].join("\n");
}
