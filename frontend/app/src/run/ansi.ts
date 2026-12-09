// Console text with ANSI escape sequences (SGR colors and styles) as styled pieces. Other
// sequences (cursor moves, erasing) are dropped. Pieces keep their style across chunks, so a
// program's output reads the same however it arrived.

export interface Style {
  /** 0–15 for the basic and bright colors, `#rrggbb` for 256 and true colors. */
  fg: number | string | null;
  bg: number | string | null;
  bold: boolean;
  dim: boolean;
  italic: boolean;
  underline: boolean;
  inverse: boolean;
}

export interface Piece {
  text: string;
  style: Style;
}

export const PLAIN: Style = { fg: null, bg: null, bold: false, dim: false, italic: false, underline: false, inverse: false };

/** The 6×6×6 cube and gray ramp of the 256 colors; 0–15 stay theme colors. */
function color256(n: number): number | string {
  if (n < 16) return n;
  const hex = (v: number) => v.toString(16).padStart(2, "0");
  if (n >= 232) {
    const level = 8 + (n - 232) * 10;
    return `#${hex(level)}${hex(level)}${hex(level)}`;
  }
  const i = n - 16;
  const level = (v: number) => (v === 0 ? 0 : 55 + v * 40);
  return `#${hex(level(Math.floor(i / 36)))}${hex(level(Math.floor(i / 6) % 6))}${hex(level(i % 6))}`;
}

function apply(style: Style, codes: number[]): Style {
  let next = { ...style };
  for (let i = 0; i < codes.length; i++) {
    const code = codes[i] ?? 0;
    if (code === 0) next = { ...PLAIN };
    else if (code === 1) next.bold = true;
    else if (code === 2) next.dim = true;
    else if (code === 3) next.italic = true;
    else if (code === 4) next.underline = true;
    else if (code === 7) next.inverse = true;
    else if (code === 22) next = { ...next, bold: false, dim: false };
    else if (code === 23) next.italic = false;
    else if (code === 24) next.underline = false;
    else if (code === 27) next.inverse = false;
    else if (code >= 30 && code <= 37) next.fg = code - 30;
    else if (code === 39) next.fg = null;
    else if (code >= 40 && code <= 47) next.bg = code - 40;
    else if (code === 49) next.bg = null;
    else if (code >= 90 && code <= 97) next.fg = code - 90 + 8;
    else if (code >= 100 && code <= 107) next.bg = code - 100 + 8;
    else if (code === 38 || code === 48) {
      const mode = codes[i + 1];
      let value: number | string | null = null;
      if (mode === 5 && codes[i + 2] !== undefined) {
        value = color256(codes[i + 2] ?? 0);
        i += 2;
      } else if (mode === 2 && codes.length >= i + 5) {
        const hex = (v: number | undefined) => Math.max(0, Math.min(255, v ?? 0)).toString(16).padStart(2, "0");
        value = `#${hex(codes[i + 2])}${hex(codes[i + 3])}${hex(codes[i + 4])}`;
        i += 4;
      } else {
        break;
      }
      if (code === 38) next.fg = value;
      else next.bg = value;
    }
  }
  return next;
}

/** Splits console output into pieces of one style, from `style` on; also the style after it. */
export function parse(text: string, style: Style = PLAIN): { pieces: Piece[]; style: Style } {
  const pieces: Piece[] = [];
  let current = style;
  let at = 0;
  const push = (end: number) => {
    if (end <= at) return;
    const part = text.slice(at, end);
    const last = pieces[pieces.length - 1];
    if (last && last.style === current) last.text += part;
    else pieces.push({ text: part, style: current });
  };
  // ESC [ params final, or ESC ] … BEL/ST (titles, hyperlinks), or a lone ESC.
  const escape = /\x1b(?:\[([0-9;?]*)([@-~])|\][^\x07\x1b]*(?:\x07|\x1b\\)|[@-_])/g;
  for (let match = escape.exec(text); match; match = escape.exec(text)) {
    push(match.index);
    at = match.index + match[0].length;
    if (match[2] === "m") {
      const codes = (match[1] ?? "").split(";").map((part) => (part === "" ? 0 : Number.parseInt(part, 10)));
      current = apply(current, codes.every(Number.isFinite) ? codes : [0]);
    }
  }
  push(text.length);
  // A carriage return without a newline starts the line again (progress bars): what came
  // before it on the line, within the piece, is dropped.
  const rewritten = pieces.map((piece) => (piece.text.includes("\r") ? { ...piece, text: rewind(piece.text) } : piece));
  return { pieces: rewritten.filter((piece) => piece.text), style: current };
}

/** `text` with each line from its last lone carriage return on. */
function rewind(text: string): string {
  return text
    .split("\n")
    .map((line) => {
      const body = line.endsWith("\r") ? line.slice(0, -1) : line;
      const at = body.lastIndexOf("\r");
      return (at < 0 ? body : body.slice(at + 1)) + (body === line ? "" : "\r");
    })
    .join("\n");
}
