// Colors written in a text: where they are, what they are, and how another is written the same
// way. A style sheet has them as values; other code as whole strings (`"#ff8800"`) or as Android
// writes them (`Color(0xFFFF8800)`).

/** Red, green and blue from 0 to 255, alpha from 0 to 1. */
export interface Color {
  r: number;
  g: number;
  b: number;
  a: number;
}

/** What a file is, for where in it a color can be. */
export type ColorPlaces = "style" | "markup" | "code";

export interface FoundColor {
  from: number;
  to: number;
  text: string;
  color: Color;
}

/** The names CSS gives colors, each with its six digits. */
const NAMES = new Map(
  `aliceblue f0f8ff antiquewhite faebd7 aqua 00ffff aquamarine 7fffd4 azure f0ffff beige f5f5dc bisque ffe4c4
black 000000 blanchedalmond ffebcd blue 0000ff blueviolet 8a2be2 brown a52a2a burlywood deb887 cadetblue 5f9ea0
chartreuse 7fff00 chocolate d2691e coral ff7f50 cornflowerblue 6495ed cornsilk fff8dc crimson dc143c cyan 00ffff
darkblue 00008b darkcyan 008b8b darkgoldenrod b8860b darkgray a9a9a9 darkgreen 006400 darkgrey a9a9a9 darkkhaki bdb76b
darkmagenta 8b008b darkolivegreen 556b2f darkorange ff8c00 darkorchid 9932cc darkred 8b0000 darksalmon e9967a
darkseagreen 8fbc8f darkslateblue 483d8b darkslategray 2f4f4f darkslategrey 2f4f4f darkturquoise 00ced1
darkviolet 9400d3 deeppink ff1493 deepskyblue 00bfff dimgray 696969 dimgrey 696969 dodgerblue 1e90ff
firebrick b22222 floralwhite fffaf0 forestgreen 228b22 fuchsia ff00ff gainsboro dcdcdc ghostwhite f8f8ff
gold ffd700 goldenrod daa520 gray 808080 green 008000 greenyellow adff2f grey 808080 honeydew f0fff0 hotpink ff69b4
indianred cd5c5c indigo 4b0082 ivory fffff0 khaki f0e68c lavender e6e6fa lavenderblush fff0f5 lawngreen 7cfc00
lemonchiffon fffacd lightblue add8e6 lightcoral f08080 lightcyan e0ffff lightgoldenrodyellow fafad2 lightgray d3d3d3
lightgreen 90ee90 lightgrey d3d3d3 lightpink ffb6c1 lightsalmon ffa07a lightseagreen 20b2aa lightskyblue 87cefa
lightslategray 778899 lightslategrey 778899 lightsteelblue b0c4de lightyellow ffffe0 lime 00ff00 limegreen 32cd32
linen faf0e6 magenta ff00ff maroon 800000 mediumaquamarine 66cdaa mediumblue 0000cd mediumorchid ba55d3
mediumpurple 9370db mediumseagreen 3cb371 mediumslateblue 7b68ee mediumspringgreen 00fa9a mediumturquoise 48d1cc
mediumvioletred c71585 midnightblue 191970 mintcream f5fffa mistyrose ffe4e1 moccasin ffe4b5 navajowhite ffdead
navy 000080 oldlace fdf5e6 olive 808000 olivedrab 6b8e23 orange ffa500 orangered ff4500 orchid da70d6
palegoldenrod eee8aa palegreen 98fb98 paleturquoise afeeee palevioletred db7093 papayawhip ffefd5 peachpuff ffdab9
peru cd853f pink ffc0cb plum dda0dd powderblue b0e0e6 purple 800080 rebeccapurple 663399 red ff0000 rosybrown bc8f8f
royalblue 4169e1 saddlebrown 8b4513 salmon fa8072 sandybrown f4a460 seagreen 2e8b57 seashell fff5ee sienna a0522d
silver c0c0c0 skyblue 87ceeb slateblue 6a5acd slategray 708090 slategrey 708090 snow fffafa springgreen 00ff7f
steelblue 4682b4 tan d2b48c teal 008080 thistle d8bfd8 tomato ff6347 turquoise 40e0d0 violet ee82ee wheat f5deb3
white ffffff whitesmoke f5f5f5 yellow ffff00 yellowgreen 9acd32`
    .split(/\s+/)
    .reduce<[string, string][]>((pairs, word, at, words) => (at % 2 ? [...pairs, [words[at - 1] as string, word]] : pairs), []),
);

const clamp = (value: number, most: number) => Math.min(Math.max(value, 0), most);
const byte = (value: number) => Math.round(clamp(value, 255));

function fromHsl(h: number, s: number, l: number): [number, number, number] {
  const turn = ((h % 360) + 360) % 360;
  const part = (n: number) => {
    const k = (n + turn / 30) % 12;
    return byte(255 * (l - s * Math.min(l, 1 - l) * Math.max(-1, Math.min(k - 3, 9 - k, 1))));
  };
  return [part(0), part(8), part(4)];
}

/** Hue in degrees, saturation and lightness from 0 to 1. */
function toHsl({ r, g, b }: Color): [number, number, number] {
  const [x, y, z] = [r / 255, g / 255, b / 255];
  const most = Math.max(x, y, z);
  const least = Math.min(x, y, z);
  const l = (most + least) / 2;
  const d = most - least;
  if (d === 0) return [0, 0, l];
  const s = d / (1 - Math.abs(2 * l - 1));
  const h = most === x ? ((y - z) / d + 6) % 6 : most === y ? (z - x) / d + 2 : (x - y) / d + 4;
  return [h * 60, s, l];
}

/** The parts of a call such as `rgb(1 2 3 / 50%)`; null when one is no plain number. */
function parts(inside: string): { value: number; percent: boolean }[] | null {
  const words = inside.trim().split(/\s*[,/]\s*|\s+/);
  if (words.length < 3 || words.length > 4) return null;
  const found = words.map((word) => /^([-+]?(?:\d+\.?\d*|\.\d+))(%|deg)?$/i.exec(word));
  return found.every((m) => m !== null) ? found.map((m) => ({ value: Number(m[1]), percent: m[2] === "%" })) : null;
}

/** The color `text` writes; null when it writes none, or one that needs working out. */
export function parseColor(text: string): Color | null {
  const word = text.trim().toLowerCase();
  const named = NAMES.get(word);
  if (named) return parseColor(`#${named}`);
  const android = /^0x([\da-f]{8})$/.exec(word)?.[1];
  if (android) return parseColor(`#${android.slice(2)}${android.slice(0, 2)}`);
  const hex = /^#([\da-f]{3,4}|[\da-f]{6}|[\da-f]{8})$/.exec(word)?.[1];
  if (hex) {
    const full = hex.length < 6 ? hex.replace(/./g, "$&$&") : hex;
    const at = (from: number) => parseInt(full.slice(from, from + 2), 16);
    return { r: at(0), g: at(2), b: at(4), a: full.length === 8 ? at(6) / 255 : 1 };
  }
  const call = /^(rgb|hsl)a?\(([^()]*)\)$/.exec(word);
  const given = call && parts(call[2] as string);
  if (!given) return null;
  const [x, y, z, alpha] = given as [(typeof given)[0], (typeof given)[0], (typeof given)[0], (typeof given)[0]?];
  const a = alpha ? clamp(alpha.percent ? alpha.value / 100 : alpha.value, 1) : 1;
  if (call[1] === "hsl") {
    const [r, g, b] = fromHsl(x.value, clamp(y.value, 100) / 100, clamp(z.value, 100) / 100);
    return { r, g, b, a };
  }
  const [r, g, b] = [x, y, z].map((part) => byte(part.percent ? part.value * 2.55 : part.value)) as [number, number, number];
  return { r, g, b, a };
}

/** The ways the picker offers to write a color. */
export type ColorForm = "hex" | "rgb" | "hsl";

const digits = (value: number) => byte(value).toString(16).padStart(2, "0");
const rounded = (value: number, places: number) => String(Number(value.toFixed(places)));

export function formatColor(color: Color, form: ColorForm): string {
  const { r, g, b, a } = color;
  if (form === "hex") return `#${digits(r)}${digits(g)}${digits(b)}${a < 1 ? digits(a * 255) : ""}`;
  const [h, s, l] = toHsl(color);
  const values = form === "rgb" ? [byte(r), byte(g), byte(b)] : [rounded(h, 0), `${rounded(s * 100, 0)}%`, `${rounded(l * 100, 0)}%`];
  return a < 1 ? `${form}a(${values.join(", ")}, ${rounded(a, 2)})` : `${form}(${values.join(", ")})`;
}

/** `color` written as `like` is: its form, its letters' case, its commas or spaces. */
export function writeColor(color: Color, like: string): string {
  if (/^0x/i.test(like)) {
    const written = digits(color.a * 255) + digits(color.r) + digits(color.g) + digits(color.b);
    return like.slice(0, 2) + (/[a-f]/.test(like.slice(2)) ? written : written.toUpperCase());
  }
  const form = /^(rgb|hsl)/i.exec(like)?.[1]?.toLowerCase() as ColorForm | undefined;
  if (!form) {
    const written = formatColor(color, "hex");
    return /^#.*[A-F]/.test(like) ? written.toUpperCase() : written;
  }
  const written = formatColor(color, form);
  if (like.includes(",")) return written;
  const [head, inside] = written.slice(0, -1).split("(") as [string, string];
  const [x, y, z, alpha] = inside.split(", ");
  return `${head.slice(0, 3)}(${x} ${y} ${z}${alpha ? ` / ${alpha}` : ""})`;
}

const LITERAL = String.raw`#(?:[\da-f]{8}|[\da-f]{6}|[\da-f]{3,4})(?![\w-])|(?:rgb|hsl)a?\([^()\n]{5,60}\)`;
const IN_STYLE = new RegExp(String.raw`${LITERAL}|(?<![\w$@#.-])[a-z]{3,20}(?![\w(.-])`, "gi");
const IN_MARKUP = new RegExp(LITERAL, "gi");
const WHOLE = new RegExp(String.raw`(?<=(["'\x60])|\[)(?:${LITERAL})(?=\1|\])|(?<=\bColor\(\s*)0x[\da-f]{8}(?=\s*\))`, "gi");

/** Whether what is at `from`..`to` of `line` is in the value of a declaration, not in a selector. */
function inValue(line: string, from: number, to: number, markup: boolean): boolean {
  const before = line.slice(0, from);
  const own = before.slice(Math.max(...[..."{};"].map((sign) => before.lastIndexOf(sign)), ...(markup ? [..."\"'"].map((sign) => before.lastIndexOf(sign)) : [])) + 1);
  if (!/^\s*["']?[-$@\w]+["']?\s*:/.test(own)) return false;
  const rest = /^[^;}"']*[;}"'{]?/.exec(line.slice(to))?.[0] ?? "";
  // `a:hover #add {` has a colon too; text of a page that has one ends in neither.
  return !rest.includes("{") && (!markup || /[;}"']$/.test(rest));
}

/** The colors in one line of a file. */
export function colorsIn(line: string, places: ColorPlaces): FoundColor[] {
  const found: FoundColor[] = [];
  const take = (pattern: RegExp, fits: (from: number, to: number, text: string) => boolean) => {
    for (const match of line.matchAll(pattern)) {
      const [text] = match;
      const from = match.index;
      const to = from + text.length;
      if (found.some((one) => one.from < to && from < one.to)) continue;
      const color = parseColor(text);
      if (color && fits(from, to, text)) found.push({ from, to, text, color });
    }
  };
  if (places === "style") take(IN_STYLE, (from, to, text) => text.endsWith(")") || inValue(line, from, to, false));
  else {
    take(WHOLE, () => true);
    if (places === "markup") take(IN_MARKUP, (from, to) => inValue(line, from, to, true));
  }
  return found.sort((a, b) => a.from - b.from);
}

/** Where colors can be in the file at `path`; null for one that is read, not run. */
export function colorPlaces(path: string): ColorPlaces | null {
  const kind = /\.([^./\\]+)$/.exec(path)?.[1]?.toLowerCase() ?? "";
  if (/^(css|scss|sass|less|pcss|postcss|styl)$/.test(kind)) return "style";
  if (/^(html?|vue|svelte|astro|svg|xml|jsp|ftl)$/.test(kind)) return "markup";
  return /^(|md|markdown|txt|log|csv|tsv|patch|diff|lock)$/.test(kind) ? null : "code";
}
