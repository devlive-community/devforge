// As much of XML as Office documents use. Elements go by their names without prefixes, attributes
// by their whole names.

const NAMED = { lt: "<", gt: ">", amp: "&", quot: '"', apos: "'" };

const plain = (text) =>
  text.includes("&")
    ? text.replace(/&(?:#x([\da-f]+)|#(\d+)|(\w+));/gi, (all, hex, number, name) => {
      if (name) return NAMED[name] ?? all;
      const code = hex ? Number.parseInt(hex, 16) : Number(number);
      return code <= 0x10ffff ? String.fromCodePoint(code) : all;
    })
    : text;

const TAG = /<(?:!--[\s\S]*?--|!\[CDATA\[([\s\S]*?)\]\]|[?!][^>]*|(\/?)([^\s/>]+)((?:"[^"]*"|'[^']*'|[^"'>])*?)(\/?))>/g;

function attributes(text) {
  const found = {};
  if (text) for (const [, name, one, two] of text.matchAll(/([^\s=]+)\s*=\s*(?:"([^"]*)"|'([^']*)')/g)) found[name] = plain(one ?? two);
  return found;
}

/** Calls `open(name, attributes)`, `text(text)` and `close(name)` for what is in `xml`. */
export function scan(xml, { open, text, close }) {
  let from = 0;
  for (const tag of xml.matchAll(TAG)) {
    if (tag.index > from) text(plain(xml.slice(from, tag.index)));
    from = tag.index + tag[0].length;
    const [, data, end, whole, given, empty] = tag;
    if (data !== undefined) text(data);
    if (!whole) continue;
    const name = whole.slice(whole.indexOf(":") + 1);
    if (!end) open(name, attributes(given));
    if (end || empty) close(name);
  }
}

/** `xml` as a tree of `{name, at, kids, text}`; `text` is that of the element itself. */
export function parse(xml) {
  const root = { name: "", at: {}, kids: [], text: "" };
  const path = [root];
  scan(xml ?? "", {
    open(name, at) {
      const one = { name, at, kids: [], text: "" };
      path.at(-1).kids.push(one);
      path.push(one);
    },
    text(text) {
      path.at(-1).text += text;
    },
    close() {
      if (path.length > 1) path.pop();
    },
  });
  return root;
}

/** The first element below `node` along `names`. */
export const under = (node, ...names) => names.reduce((at, name) => at?.kids.find((kid) => kid.name === name), node);

/** All elements called `name` below `node`, however deep. */
export const all = (node, name) => (node ? node.kids.flatMap((kid) => [...(kid.name === name ? [kid] : []), ...all(kid, name)]) : []);

/** The attribute of `node` called `name`, with or without a prefix. */
export function value(node, name) {
  for (const [key, text] of Object.entries(node?.at ?? {})) if (key === name || key.endsWith(`:${name}`)) return text;
  return undefined;
}

/** What the part `name` of `zip` refers to, by id: `{type, target, outside}` with whole names. */
export async function relations(zip, name) {
  const cut = name.lastIndexOf("/") + 1;
  const [folder, own] = [name.slice(0, cut), name.slice(cut)];
  const found = new Map();
  for (const one of all(parse(await zip.text(`${folder}_rels/${own}.rels`)), "Relationship")) {
    const outside = one.at.TargetMode === "External";
    const target = one.at.Target ?? "";
    const parts = [];
    for (const part of (target.startsWith("/") ? target : folder + target).split("/")) {
      if (part === "..") parts.pop();
      else if (part && part !== ".") parts.push(part);
    }
    found.set(one.at.Id, { type: (one.at.Type ?? "").split("/").pop(), target: outside ? target : parts.join("/"), outside });
  }
  return found;
}

/** The main part of the document, whatever it is called. */
export async function mainPart(zip) {
  for (const { type, target } of (await relations(zip, "")).values()) if (type === "officeDocument") return target;
  return null;
}
