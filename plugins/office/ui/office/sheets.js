// The cells of a workbook: `{sheets: [{name, hidden, rows, columns, widths}]}`; `rows` is a map
// from the row to a map from the column, both from 0, to `{text, formula?, number?}`.

import { all, parse, relations, scan, under, value } from "./xml.js";

/** The most cells kept, over all sheets. */
const MOST = 3_000_000;

/** `B12` as `[row, column]`, from 0. */
export function placeOf(name) {
  const [, letters, digits] = /^\$?([A-Z]+)\$?(\d+)$/.exec(name) ?? [];
  if (!letters) return null;
  return [Number(digits) - 1, [...letters].reduce((n, letter) => n * 26 + letter.charCodeAt(0) - 64, 0) - 1];
}

/** The letters of a column. */
export function lettersOf(column) {
  let text = "";
  for (let n = column + 1; n > 0; n = Math.floor((n - 1) / 26)) text = String.fromCharCode(65 + ((n - 1) % 26)) + text;
  return text;
}

const BUILT_IN = { 1: "0", 2: "0.00", 3: "#,##0", 4: "#,##0.00", 9: "0%", 10: "0.00%", 14: "y-m-d", 15: "y-m-d", 16: "y-m-d", 17: "y-m-d", 18: "h:mm", 19: "h:mm:ss", 20: "h:mm", 21: "h:mm:ss", 22: "y-m-d h:mm", 37: "#,##0", 38: "#,##0", 39: "#,##0.00", 40: "#,##0.00", 45: "h:mm:ss", 46: "h:mm:ss", 47: "h:mm:ss" };

const two = (n) => String(n).padStart(2, "0");

/** `number` in the way of `format`: dates, times, percentages, decimals and thousands. */
export function shown(number, format = "", from1904 = false) {
  // What is quoted or in brackets is no part of the pattern; the first is for positive numbers.
  const pattern = format.replace(/"[^"]*"|\\.|\[(?!h|m|s)[^\]]*\]|[_*]./gi, "").split(";")[0].toLowerCase();
  if (/[ymdhs]/.test(pattern.replace("general", "")) && number >= 0 && number < 2_958_466) {
    const [day, time] = [/[yd]/.test(pattern) || (/m/.test(pattern) && !/[hs]/.test(pattern)), /[hs]/.test(pattern)];
    // Days since the last of 1899, with a 29th of February in 1900 that never was.
    const days = number + (from1904 ? 1462 : number < 60 ? 1 : 0);
    const at = new Date(Math.round((days - 25_569) * 86_400) * 1000);
    const date = `${at.getUTCFullYear()}-${two(at.getUTCMonth() + 1)}-${two(at.getUTCDate())}`;
    const hours = pattern.includes("[h") ? Math.floor(number * 24 + 1e-9) : at.getUTCHours();
    const clock = `${two(hours)}:${two(at.getUTCMinutes())}${/s/.test(pattern) ? `:${two(at.getUTCSeconds())}` : ""}`;
    return day && time ? `${date} ${clock}` : time ? clock : date;
  }
  if (/[0#]/.test(pattern) && !/e[+-]/.test(pattern) && !pattern.includes("/")) {
    const [, places = ""] = /\.([0#]*)/.exec(pattern) ?? [];
    const share = pattern.includes("%");
    const text = (share ? number * 100 : number).toLocaleString("en-US", {
      useGrouping: /#,#|0,0/.test(pattern), minimumFractionDigits: (places.match(/0/g) ?? []).length, maximumFractionDigits: places.length,
    });
    return share ? `${text}%` : text;
  }
  // Without what is only there because the number is kept in twos.
  return String(Number(number.toPrecision(15)));
}

/** The text of a string item, without the reading aids of East Asian texts. */
const words = (item) => item.kids.map((kid) => (kid.name === "t" ? kid.text : kid.name === "r" ? (under(kid, "t")?.text ?? "") : "")).join("");

function cells(xml, { strings, formats, from1904, left }) {
  const sheet = { rows: new Map(), columns: 0, count: 0, widths: new Map(), cut: false };
  let [row, column] = [-1, -1];
  let cell = null;
  let into = null;
  let kept = 0;
  scan(xml, {
    open(name, at) {
      if (name === "row") {
        row = at.r ? Number(at.r) - 1 : row + 1;
        column = -1;
      } else if (name === "c") {
        const place = at.r ? placeOf(at.r) : null;
        column = place ? place[1] : column + 1;
        cell = { type: at.t ?? "n", style: Number(at.s ?? 0), v: "", f: "", t: "" };
      } else if (name === "col" && at.customWidth !== "0") {
        for (let n = Number(at.min) - 1; n < Math.min(Number(at.max), Number(at.min) + 1000); n += 1) sheet.widths.set(n, at.hidden === "1" ? 0 : Math.round(Number(at.width) * 7 + 5));
      } else if (cell && ["v", "f", "t"].includes(name)) into = name;
      else if (name === "rPh") into = null;
    },
    text(text) {
      if (cell && into) cell[into] += text;
    },
    close(name) {
      if (name === into) into = null;
      if (name !== "c" || !cell) return;
      const { type, style, v, f, t } = cell;
      cell = null;
      const number = type === "n" && v !== "" && Number.isFinite(Number(v));
      const text = type === "s" ? (strings[Number(v)] ?? "") : type === "inlineStr" ? t : type === "b" ? (v === "1" ? "TRUE" : "FALSE") : number ? shown(Number(v), formats[style], from1904) : v;
      if (text === "" && f === "") return;
      if (kept >= left) return void (sheet.cut = true);
      kept += 1;
      if (!sheet.rows.has(row)) sheet.rows.set(row, new Map());
      sheet.rows.get(row).set(column, { text, ...(f ? { formula: f } : {}), ...(number ? { number } : {}) });
      sheet.columns = Math.max(sheet.columns, column + 1);
      sheet.count = Math.max(sheet.count, row + 1);
    },
  });
  return { ...sheet, kept };
}

export async function readSheets(zip, main) {
  const refers = await relations(zip, main);
  const text = async (type) => zip.text([...refers.values()].find((one) => one.type === type)?.target ?? "");
  const strings = (under(parse(await text("sharedStrings")), "sst")?.kids ?? []).filter((kid) => kid.name === "si").map(words);
  const looks = parse(await text("styles"));
  const own = new Map(all(looks, "numFmt").map((one) => [one.at.numFmtId, one.at.formatCode]));
  const formats = (under(looks, "styleSheet", "cellXfs")?.kids ?? []).map((one) => own.get(one.at.numFmtId) ?? BUILT_IN[one.at.numFmtId] ?? "");
  const book = parse(await zip.text(main));
  const from1904 = ["1", "true"].includes(value(all(book, "workbookPr")[0], "date1904"));
  const sheets = [];
  let left = MOST;
  for (const one of under(book, "workbook", "sheets")?.kids ?? []) {
    const part = refers.get(one.at["r:id"]);
    // A sheet may be a chart, which has no cells.
    const xml = part?.type === "worksheet" ? await zip.text(part.target) : "";
    const { kept, ...sheet } = cells(xml ?? "", { strings, formats, from1904, left });
    left -= kept;
    sheets.push({ name: one.at.name ?? "", hidden: (one.at.state ?? "visible") !== "visible", ...sheet });
  }
  return { kind: "sheets", sheets };
}
