// Documents as text for the AI: Markdown for words and slides, lines with tabs for cells. What
// is told about the text is for the model, so in one language.

import { lettersOf } from "./sheets.js";

/** The most text given; no model reads more. */
const MOST = 2_000_000;

export const said = (runs) => runs.map(({ text }) => text).join("");

/** `blocks` as Markdown. */
export function markdown(blocks) {
  return blocks.map((block, i) => {
    if (block.kind === "picture") return `(picture${block.about ? `: ${block.about}` : ""})\n`;
    if (block.kind === "table") {
      const rows = block.rows.map((row) => `| ${row.map((cell) => markdown(cell.blocks).replaceAll("|", "\\|").trim().replace(/\n+/g, " ")).join(" | ")} |`);
      const line = `|${" --- |".repeat(Math.max(1, block.rows[0]?.length ?? 1))}`;
      return `${[rows[0] ?? "", line, ...rows.slice(1)].join("\n")}\n`;
    }
    const text = said(block.runs).trim();
    if (!text) return "";
    if (block.level) return `${"#".repeat(block.level)} ${block.mark ? `${block.mark} ` : ""}${text}\n`;
    if (block.mark === undefined) return `${text}\n`;
    const next = blocks[i + 1];
    return `${"  ".repeat(block.depth ?? 0)}${block.mark === "•" ? "-" : block.mark} ${text}${next?.mark === undefined || next?.level ? "\n" : ""}`;
  }).filter(Boolean).join("\n");
}

function* parts(document) {
  if (document.kind === "word") yield markdown(document.blocks);
  else if (document.kind === "slides") {
    for (const [i, slide] of document.slides.entries()) {
      yield `=== Slide ${i + 1} of ${document.slides.length}${slide.title ? `: ${slide.title}` : ""} ===\n${markdown(slide.blocks)}${slide.notes ? `\nNotes: ${slide.notes}\n` : ""}`;
    }
  } else {
    for (const sheet of document.sheets) {
      yield `=== Sheet "${sheet.name}"${sheet.hidden ? " (hidden)" : ""}: ${sheet.count} rows, ${sheet.columns} columns ===`;
      if (sheet.columns) yield `\t${Array.from({ length: sheet.columns }, (_, n) => lettersOf(n)).join("\t")}`;
      for (const [row, cells] of [...sheet.rows].sort(([a], [b]) => a - b)) {
        const last = Math.max(...cells.keys());
        const line = Array.from({ length: last + 1 }, (_, n) => {
          const cell = cells.get(n);
          return cell ? cell.text.replace(/[\t\r\n]+/g, " ") + (cell.formula ? ` {=${cell.formula}}` : "") : "";
        });
        yield `${row + 1}\t${line.join("\t")}`;
      }
      if (sheet.cut) yield "(the rest of the sheet is left out)";
    }
  }
}

/** All of the document, as much as may be of use; empty when it has no text. */
export function textOf(document, most = MOST) {
  const found = [];
  let length = 0;
  for (const part of parts(document)) {
    if (length + part.length > most) {
      found.push(part.slice(0, most - length), "(the rest of the document is left out)");
      break;
    }
    found.push(part);
    length += part.length + 1;
  }
  return found.join("\n").trim();
}
