// Tables written as text: values separated by commas, tabs or the like (CSV).

export interface TableRow {
  /** The line it begins on, from 0. */
  line: number;
  cells: string[];
}

const SEPARATORS = [",", ";", "\t", "|"];

/** What separates the values of `text`: the sign its first line has most of, outside quotes. */
export function separatorOf(text: string): string {
  const counts = new Map<string, number>();
  let quoted = false;
  for (const c of text) {
    if (c === '"') quoted = !quoted;
    else if (!quoted && c === "\n") {
      if (counts.size > 0) break;
    } else if (!quoted && SEPARATORS.includes(c)) counts.set(c, (counts.get(c) ?? 0) + 1);
  }
  return SEPARATORS.reduce((best, c) => ((counts.get(c) ?? 0) > (counts.get(best) ?? 0) ? c : best), ",");
}

/** The rows of `text`; empty lines are none. A quoted value may hold separators and lines. */
export function parseTable(text: string, separator = separatorOf(text)): TableRow[] {
  const rows: TableRow[] = [];
  let [line, start] = [0, 0];
  let cells: string[] = [];
  let at = 0;
  const end = () => {
    if (cells.length > 1 || cells[0] !== "") rows.push({ line: start, cells });
    cells = [];
    start = line;
  };
  while (at <= text.length) {
    let value = "";
    if (text[at] === '"') {
      at += 1;
      for (;;) {
        const close = text.indexOf('"', at);
        const part = text.slice(at, close < 0 ? text.length : close);
        for (const c of part) if (c === "\n") line += 1;
        value += part;
        at = close < 0 ? text.length : close + 1;
        if (close < 0 || text[at] !== '"') break;
        value += '"';
        at += 1;
      }
    }
    // The rest of the value, or all of one without quotes.
    let stop = at;
    while (stop < text.length && text[stop] !== separator && text[stop] !== "\n") stop += 1;
    value += text.slice(at, stop).replace(/\r$/, "");
    cells.push(value);
    at = stop + 1;
    if (stop >= text.length || text[stop] === "\n") {
      if (stop < text.length) line += 1;
      end();
      if (stop >= text.length) break;
    }
  }
  return rows;
}

const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });
const amount = (value: string) => (value.trim() === "" ? Number.NaN : Number(value));

/** `rows` holding all of `words`, ordered by `column` when there is one; empty values last. */
export function arrange(rows: TableRow[], words: string[], column: number | null, descending: boolean): TableRow[] {
  const found = words.length === 0 ? rows : rows.filter((row) => words.every((word) => row.cells.some((cell) => cell.toLowerCase().includes(word))));
  if (column === null) return found;
  const way = descending ? -1 : 1;
  return [...found].sort((a, b) => {
    const [x, y] = [a.cells[column] ?? "", b.cells[column] ?? ""];
    if (x === "" || y === "") return x === y ? 0 : x === "" ? 1 : -1;
    const [m, n] = [amount(x), amount(y)];
    return way * (Number.isNaN(m) || Number.isNaN(n) ? collator.compare(x, y) : m - n);
  });
}
