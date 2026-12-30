// The icons of what code is made of, the same in completion lists, the structure of a file and
// the hierarchies. Types and what can be called are circles, what holds a value is a square,
// each with its letter; the rest are small drawings. The colors are those of the code. A set of
// icons of a plugin comes before them.

export interface SymbolLook {
  /** What is around the letter; none: `paths` are drawn. */
  shape: "circle" | "square" | null;
  letter: string;
  paths: string[];
  /** A color of the theme. */
  color: string;
}

const badge = (shape: "circle" | "square", letter: string, color: string): SymbolLook => ({ shape, letter, paths: [], color: `var(--df-syntax-${color})` });
/** Lines on a field of 24 by 24. */
const drawn = (color: string, ...paths: string[]): SymbolLook => ({ shape: null, letter: "", paths, color });

const PACKAGE = drawn("var(--df-fg-muted)", "M21 8v8l-9 5-9-5V8l9-5Z", "m3 8 9 5 9-5", "M12 13v8");
const KEYWORD = drawn("var(--df-syntax-keyword)", "m8 6-6 6 6 6", "m16 6 6 6-6 6");
const TEXT = drawn("var(--df-fg-subtle)", "M4 7h16", "M4 12h16", "M4 17h10");
const METHOD = badge("circle", "m", "function");
const PROPERTY = badge("square", "p", "property");

const LOOKS: Record<string, SymbolLook> = {
  class: badge("circle", "C", "type"),
  struct: badge("circle", "S", "type"),
  interface: badge("circle", "I", "string"),
  enum: badge("circle", "E", "number"),
  record: badge("circle", "R", "type"),
  annotation: badge("circle", "@", "annotation"),
  typeParameter: badge("circle", "T", "type-parameter"),
  method: METHOD,
  function: badge("circle", "ƒ", "function"),
  constructor: badge("circle", "c", "function"),
  initializer: badge("circle", "i", "function"),
  field: badge("square", "f", "property"),
  property: PROPERTY,
  key: PROPERTY,
  variable: badge("square", "v", "annotation"),
  constant: badge("square", "c", "number"),
  enumMember: badge("square", "e", "number"),
  value: badge("square", "=", "string"),
  unit: badge("square", "u", "number"),
  operator: badge("square", "+", "keyword"),
  module: PACKAGE,
  namespace: PACKAGE,
  package: PACKAGE,
  keyword: KEYWORD,
  text: TEXT,
  snippet: drawn("var(--df-syntax-annotation)", "M4 8V6a2 2 0 0 1 2-2h2", "M16 4h2a2 2 0 0 1 2 2v2", "M20 16v2a2 2 0 0 1-2 2h-2", "M8 20H6a2 2 0 0 1-2-2v-2", "M8 10h8", "M8 14h5"),
  element: drawn("var(--df-syntax-type)", "m7 7-5 5 5 5", "m17 7 5 5-5 5", "m14 4-4 16"),
  event: drawn("var(--df-syntax-annotation)", "M13 2 4 14h7l-1 8 9-12h-7Z"),
  color: drawn("var(--df-syntax-property)", "M12 3s-7 7-7 11a7 7 0 0 0 14 0c0-4-7-11-7-11Z"),
  reference: drawn("var(--df-fg-muted)", "M10 14a4 4 0 0 0 6 0l4-4a4 4 0 0 0-6-6l-1 1", "M14 10a4 4 0 0 0-6 0l-4 4a4 4 0 0 0 6 6l1-1"),
};

const OTHER = drawn("var(--df-fg-muted)", "M4 9h16", "M4 15h16", "M10 3 8 21", "M16 3l-2 18");

/** Whether `kind` has an icon of its own. */
export function isSymbol(kind: string): boolean {
  return Object.hasOwn(LOOKS, kind);
}

/** What a symbol of `kind` looks like; one nobody knows gets a plain mark. */
export function symbolLook(kind: string): SymbolLook {
  return isSymbol(kind) ? LOOKS[kind]! : OTHER;
}

type Attributes = Record<string, string>;

/** The icon as elements with their attributes, for whoever draws it. */
export function symbolParts(look: SymbolLook): { box: string; parts: { tag: "circle" | "rect" | "text" | "path"; attributes: Attributes; text?: string }[] } {
  if (!look.shape) {
    const lines = { fill: "none", stroke: "currentColor", strokeWidth: "2", strokeLinecap: "round", strokeLinejoin: "round" };
    return { box: "0 0 24 24", parts: look.paths.map((d) => ({ tag: "path", attributes: { d, ...lines } })) };
  }
  const around = { fill: "currentColor", fillOpacity: "0.16", stroke: "currentColor", strokeWidth: "1.2" };
  return {
    box: "0 0 16 16",
    parts: [
      look.shape === "circle"
        ? { tag: "circle", attributes: { cx: "8", cy: "8", r: "7", ...around } }
        : { tag: "rect", attributes: { x: "1.5", y: "1.5", width: "13", height: "13", rx: "3", ...around } },
      {
        tag: "text",
        attributes: { x: "8", y: /[A-Z]/.test(look.letter) ? "11.6" : "11.2", textAnchor: "middle", fontSize: "10", fontWeight: "700", fontFamily: "var(--font-sans)", fill: "currentColor" },
        text: look.letter,
      },
    ],
  };
}

let pictures: (kind: string) => string | null = () => null;

/** Where the pictures of symbols come from, as addresses of images; null: drawn here. */
export function setSymbolPictures(from: (kind: string) => string | null): void {
  pictures = from;
}

const SPACE = "http://www.w3.org/2000/svg";

/** The icon of a symbol of `kind`, `size` pixels wide and high. */
export function symbolIcon(kind: string, size: number): HTMLElement | SVGElement {
  const source = pictures(kind);
  if (source) return Object.assign(document.createElement("img"), { src: source, alt: "", width: size, height: size, draggable: false });
  const look = symbolLook(kind);
  const { box, parts } = symbolParts(look);
  const svg = document.createElementNS(SPACE, "svg");
  svg.setAttribute("viewBox", box);
  svg.setAttribute("width", String(size));
  svg.setAttribute("height", String(size));
  svg.style.color = look.color;
  for (const { tag, attributes, text } of parts) {
    const part = svg.appendChild(document.createElementNS(SPACE, tag));
    for (const [name, value] of Object.entries(attributes)) part.setAttribute(name.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`), value);
    if (text !== undefined) part.textContent = text;
  }
  return svg;
}
