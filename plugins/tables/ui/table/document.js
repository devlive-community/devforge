// A file of separated values. Each cell keeps the characters it has in the file, so that a
// change writes the changed cells only and leaves the quotes and line ends of all others.
//
// A table is `{ delimiter, mark, rows: [{ cells: [raw], end }] }`: `mark` the byte order mark
// the file starts with, or nothing, `end` what ends the row's line, empty at the end of a file.

export const DELIMITERS = [",", "\t", ";", "|"];
const MARK = "\ufeff";

/** The rows of `text`. A quote that is never closed takes in the rest of the file. */
export function parse(text, delimiter) {
  const mark = text.startsWith(MARK) ? MARK : "";
  const rows = [];
  let cells = [];
  let at = mark.length;
  while (at < text.length) {
    const start = at;
    if (text[at] === '"') {
      at += 1;
      for (;;) {
        const quote = text.indexOf('"', at);
        if (quote < 0) at = text.length;
        else if (text[quote + 1] === '"') {
          at = quote + 2;
          continue;
        } else at = quote + 1;
        break;
      }
    }
    while (at < text.length && text[at] !== delimiter && text[at] !== "\n" && text[at] !== "\r") at += 1;
    cells.push(text.slice(start, at));
    if (at < text.length && text[at] === delimiter) {
      at += 1;
      if (at < text.length) continue;
      // The file ends behind a delimiter: one more, empty cell.
      cells.push("");
    }
    const end = text.startsWith("\r\n", at) ? "\r\n" : at < text.length ? text[at] : "";
    at += end.length;
    rows.push({ cells, end });
    cells = [];
  }
  return { delimiter, mark, rows };
}

export const write = (table) => table.mark + table.rows.map((row) => row.cells.join(table.delimiter) + row.end).join("");

/** What the characters `raw` of a cell say. */
export function valueOf(raw) {
  if (raw === undefined) return "";
  if (raw[0] !== '"') return raw;
  let at = 1;
  for (;;) {
    const quote = raw.indexOf('"', at);
    if (quote < 0) return raw.slice(1).replaceAll('""', '"');
    if (raw[quote + 1] !== '"') return raw.slice(1, quote).replaceAll('""', '"') + raw.slice(quote + 1);
    at = quote + 2;
  }
}

/** The characters for `value`, in quotes where it needs them or `quoted`. */
export function rawOf(value, delimiter, quoted = false) {
  const needs = quoted || value.includes(delimiter) || value.startsWith('"') || /[\r\n]/.test(value);
  return needs ? `"${value.replaceAll('"', '""')}"` : value;
}

/** The delimiter of the file `name`: the one that splits its first lines most evenly. */
export function guessDelimiter(text, name) {
  const wanted = /\.tsv$/i.test(name) ? "\t" : /\.psv$/i.test(name) ? "|" : ",";
  const start = text.slice(0, 20_000);
  let best = { delimiter: wanted, score: 0 };
  for (const delimiter of [wanted, ...DELIMITERS.filter((d) => d !== wanted)]) {
    const rows = parse(start, delimiter).rows.slice(0, 20).filter((row) => !isBlank(row));
    // The last one may have been cut off.
    if (rows.length > 1 && start.length < text.length) rows.pop();
    const width = rows[0]?.cells.length ?? 0;
    if (width < 2) continue;
    const score = rows.filter((row) => row.cells.length === width).length / rows.length;
    if (score > best.score) best = { delimiter, score };
  }
  return best.delimiter;
}

/** A line with nothing in it. */
export const isBlank = (row) => row.cells.length === 1 && row.cells[0] === "";

export const widthOf = (table) => table.rows.reduce((most, row) => Math.max(most, row.cells.length), 0);

const NUMBER = /^\s*[-+]?(\d+(\.\d*)?|\.\d+)(e[-+]?\d+)?\s*%?\s*$/i;
export const isNumber = (value) => NUMBER.test(value);

/** Whether the first row looks like the names of the columns. */
export function hasHeader(table) {
  const [first] = table.rows;
  if (!first || table.rows.length < 2) return false;
  const names = first.cells.map(valueOf);
  return names.every((name) => name.trim() !== "" && !isNumber(name)) && new Set(names).size === names.length;
}

/** The rows with another number of cells than most; blank lines aside. */
export function uneven(table) {
  const counts = new Map();
  for (const row of table.rows) if (!isBlank(row)) counts.set(row.cells.length, (counts.get(row.cells.length) ?? 0) + 1);
  const usual = [...counts].sort((a, b) => b[1] - a[1])[0]?.[0];
  const found = [];
  if (counts.size > 1) table.rows.forEach((row, index) => !isBlank(row) && row.cells.length !== usual && found.push(index));
  return found;
}

const words = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });

/** Numbers before other values, by size; empty cells last whichever way it is sorted. */
export function compare(a, b, down) {
  if (a === "" || b === "") return a === b ? 0 : a === "" ? 1 : -1;
  const numbers = [isNumber(a), isNumber(b)];
  const order = numbers[0] && numbers[1] ? parseFloat(a) - parseFloat(b) : numbers[0] !== numbers[1] ? (numbers[0] ? -1 : 1) : words.compare(a, b);
  return down ? -order : order;
}

/** The numbers of the rows to show: those holding `filter`, in the order of `sort` (`{ column, down }`). */
export function shownRows(table, { header, filter, sort }) {
  const wanted = filter.trim().toLowerCase();
  const rows = [];
  for (let index = header ? 1 : 0; index < table.rows.length; index += 1) {
    if (!wanted || table.rows[index].cells.some((raw) => valueOf(raw).toLowerCase().includes(wanted))) rows.push(index);
  }
  if (!sort) return rows;
  const values = new Map(rows.map((index) => [index, valueOf(table.rows[index].cells[sort.column])]));
  return rows.sort((a, b) => compare(values.get(a), values.get(b), sort.down) || a - b);
}

/** The line end the file uses. */
const lineEnd = (table) => table.rows.find((row) => row.end)?.end ?? "\n";

export function setCell(table, row, column, value) {
  const { cells } = table.rows[row];
  if (valueOf(cells[column]) === value) return false;
  while (cells.length <= column) cells.push("");
  cells[column] = rawOf(value, table.delimiter, cells[column].startsWith('"'));
  return true;
}

/** Puts `count` empty rows before the row `at`. */
export function insertRows(table, at, count = 1) {
  const end = lineEnd(table);
  const width = Math.max(1, table.rows[Math.min(at, table.rows.length - 1)]?.cells.length ?? 1);
  const added = Array.from({ length: count }, () => ({ cells: Array(width).fill(""), end }));
  const before = table.rows[at - 1];
  if (at === table.rows.length && before && !before.end) {
    before.end = end;
    added[count - 1].end = "";
  }
  table.rows.splice(at, 0, ...added);
}

export function deleteRows(table, rows) {
  const gone = new Set(rows);
  const last = table.rows.at(-1)?.end;
  table.rows = table.rows.filter((_, index) => !gone.has(index));
  const now = table.rows.at(-1);
  if (now && last === "") now.end = "";
}

export function insertColumn(table, at) {
  const width = widthOf(table);
  for (const row of table.rows) {
    if (width > 1 && isBlank(row)) continue;
    // A row that is too short stays so, unless the column is among its own.
    if (at <= row.cells.length) row.cells.splice(at, 0, "");
  }
}

export function deleteColumns(table, from, to) {
  for (const row of table.rows) {
    row.cells.splice(from, to - from + 1);
    if (row.cells.length === 0) row.cells.push("");
  }
}

/** The name of the column `index` without a header: A, B, …, Z, AA. */
export function letters(index) {
  let name = "";
  for (let rest = index + 1; rest > 0; rest = Math.floor((rest - 1) / 26)) name = String.fromCharCode(65 + ((rest - 1) % 26)) + name;
  return name;
}

/** Cells for the clipboard, and back: tab separated, as spreadsheets do it. */
export const toClipboard = (values) => values.map((row) => row.map((value) => (/["\t\r\n]/.test(value) ? `"${value.replaceAll('"', '""')}"` : value)).join("\t")).join("\n");
export const fromClipboard = (text) => parse(text, "\t").rows.map((row) => row.cells.map(valueOf));

/** `values` as a Markdown table under `names`; what is left of `|` and line breaks stays in its cell. */
export function toMarkdown(names, values) {
  const line = (cells) => `| ${cells.map((cell) => cell.trim().replaceAll("|", "\\|").replace(/\r\n|\r|\n/g, "<br>")).join(" | ")} |`;
  const numbers = names.map((_, at) => values.some((row) => row[at] !== "") && values.every((row) => row[at] === "" || isNumber(row[at])));
  return [line(names), `| ${numbers.map((number) => (number ? "---:" : "---")).join(" | ")} |`, ...values.map(line), ""].join("\n");
}

/** Decimal numbers added without losing a digit; those with an exponent as the computer adds them. */
function sumOf(numbers) {
  const parts = numbers.map((text) => /^([-+]?)(\d*)\.?(\d*)$/.exec(text));
  if (parts.some((part) => !part)) return String(Number(numbers.reduce((sum, text) => sum + Number(text), 0).toPrecision(15)));
  const places = Math.max(...parts.map((part) => part[3].length));
  const whole = parts.reduce((sum, [, sign, before, after]) => {
    const size = BigInt(`${before}${after.padEnd(places, "0")}` || "0");
    return sign === "-" ? sum - size : sum + size;
  }, 0n);
  const digits = String(whole < 0n ? -whole : whole).padStart(places + 1, "0");
  const after = places ? digits.slice(-places).replace(/0+$/, "") : "";
  return `${whole < 0n ? "-" : ""}${digits.slice(0, digits.length - places)}${after && `.${after}`}`;
}

/**
 * What the chosen cells come to: how many are filled, and the sum, average, least and most of the
 * numbers among them; null without numbers.
 */
export function statistics(values) {
  const filled = values.filter((value) => value.trim() !== "");
  const numbers = filled.filter(isNumber).map((value) => value.replace(/[\s%]/g, ""));
  if (numbers.length === 0) return { filled: filled.length, numbers: null };
  const sum = sumOf(numbers);
  const [least, most] = numbers.reduce(([low, high], text) => [Number(text) < Number(low) ? text : low, Number(text) > Number(high) ? text : high], [numbers[0], numbers[0]]);
  return { filled: filled.length, numbers: { count: numbers.length, sum, average: String(Number((Number(sum) / numbers.length).toPrecision(12))), least, most } };
}
