// The words of a text document as blocks: `{kind: "text", level?, mark?, depth?, runs}` (`level` of
// a heading, `mark` of a list), `{kind: "table", rows}` with blocks in its cells, and
// `{kind: "picture", part, about}`. A run is `{text, bold, italic, under, strike, raise, link}`.

import { all, parse, relations, under, value } from "./xml.js";

const on = (node) => node !== undefined && !["0", "false", "none", "off"].includes(value(node, "val") ?? "");

/** What is drawn in a list for the number `n`. */
function counted(n, format) {
  if (format === "lowerLetter" || format === "upperLetter") {
    const letter = String.fromCharCode(97 + ((n - 1) % 26)).repeat(Math.ceil(n / 26));
    return format === "upperLetter" ? letter.toUpperCase() : letter;
  }
  if (format === "lowerRoman" || format === "upperRoman") {
    let [text, rest] = ["", n];
    for (const [sign, worth] of [["m", 1000], ["cm", 900], ["d", 500], ["cd", 400], ["c", 100], ["xc", 90], ["l", 50], ["xl", 40], ["x", 10], ["ix", 9], ["v", 5], ["iv", 4], ["i", 1]]) {
      while (rest >= worth) {
        text += sign;
        rest -= worth;
      }
    }
    return format === "upperRoman" ? text.toUpperCase() : text;
  }
  return String(n);
}

/** Tells the mark of each paragraph of a list, counting as it goes. */
function lists(root) {
  const kinds = new Map(all(root, "abstractNum").map((one) => [value(one, "abstractNumId"), new Map(one.kids.filter((kid) => kid.name === "lvl").map((level) => [
    Number(value(level, "ilvl")),
    { format: value(under(level, "numFmt"), "val") ?? "decimal", text: value(under(level, "lvlText"), "val") ?? "", start: Number(value(under(level, "start"), "val") ?? 1) },
  ]))]));
  const used = new Map(all(root, "num").map((one) => [value(one, "numId"), value(under(one, "abstractNumId"), "val")]));
  const counts = new Map();
  return (id, depth) => {
    const kind = used.get(id);
    const levels = kinds.get(kind);
    const level = levels?.get(depth);
    if (!level) return id && id !== "0" ? "•" : undefined;
    const at = counts.get(kind) ?? [];
    counts.set(kind, at);
    at[depth] = (at[depth] ?? level.start - 1) + 1;
    at.length = depth + 1;
    if (level.format === "bullet") return "•";
    if (level.format === "none") return "";
    return level.text.replace(/%(\d)/g, (_, digit) => {
      const one = levels.get(Number(digit) - 1);
      return counted(at[Number(digit) - 1] ?? one?.start ?? 1, one?.format);
    });
  };
}

/** The styles of paragraphs: the level of a heading, and the list they belong to. */
function styles(root) {
  const known = new Map(all(root, "style").map((one) => [value(one, "styleId"), one]));
  return (id) => {
    const found = {};
    // A style takes over from the one it is based on.
    for (let one = known.get(id), steps = 0; one && steps < 20; steps += 1) {
      const name = value(under(one, "name"), "val")?.toLowerCase() ?? "";
      const outline = value(under(one, "pPr", "outlineLvl"), "val");
      found.level ??= name === "title" ? 1 : /^heading [1-9]$/.test(name) ? Number(name.slice(8)) : outline !== undefined && Number(outline) < 9 ? Number(outline) + 1 : undefined;
      found.list ??= under(one, "pPr", "numPr");
      one = known.get(value(under(one, "basedOn"), "val"));
    }
    return found;
  };
}

export async function readWord(zip, main) {
  const refers = await relations(zip, main);
  const part = async (type) => parse(await zip.text([...refers.values()].find((one) => one.type === type)?.target ?? ""));
  const styled = styles(await part("styles"));
  const marked = lists(await part("numbering"));
  const body = all(parse(await zip.text(main)), "body")[0];

  function runs(node, look, out) {
    for (const kid of node.kids) {
      if (kid.name === "r") {
        const own = under(kid, "rPr");
        const raise = value(under(own, "vertAlign"), "val");
        const now = {
          ...look, bold: on(under(own, "b")), italic: on(under(own, "i")), under: on(under(own, "u")), strike: on(under(own, "strike")),
          raise: raise === "superscript" ? 1 : raise === "subscript" ? -1 : 0,
        };
        if (on(under(own, "vanish"))) continue;
        for (const one of kid.kids) {
          const text = one.name === "t" ? one.text : one.name === "tab" ? "\t" : one.name === "br" || one.name === "cr" ? "\n" : one.name === "noBreakHyphen" ? "\u2011" : null;
          if (text) out.runs.push({ ...now, text });
          else if (["drawing", "pict", "object", "AlternateContent"].includes(one.name)) drawings(one, out);
        }
      } else if (kid.name === "hyperlink") {
        const link = refers.get(value(kid, "id"));
        runs(kid, link?.outside ? { ...look, link: link.target } : look, out);
      } else if (!["del", "moveFrom", "pPr"].includes(kid.name)) runs(kid, look, out);
    }
  }

  /** The pictures and the boxes of text in `node`; of two ways to say the same, the first. */
  function drawings(node, out) {
    if (node.name === "AlternateContent") return void (node.kids[0] && drawings(node.kids[0], out));
    if (node.name === "txbxContent") return void out.after.push(...blocks(node));
    if (node.name === "blip" || node.name === "imagedata") {
      const picture = refers.get(value(node, node.name === "blip" ? "embed" : "id"));
      if (picture && !picture.outside) out.after.push({ kind: "picture", part: picture.target, about: out.about ?? "" });
      return;
    }
    if (node.name === "docPr") out.about = node.at.descr ?? "";
    for (const kid of node.kids) drawings(kid, out);
  }

  function blocks(node) {
    const found = [];
    for (const kid of node.kids) {
      if (kid.name === "p") {
        const own = under(kid, "pPr");
        const style = styled(value(under(own, "pStyle"), "val"));
        const outline = value(under(own, "outlineLvl"), "val");
        const level = outline !== undefined && Number(outline) < 9 ? Number(outline) + 1 : style.level;
        const list = under(own, "numPr") ?? style.list;
        const out = { runs: [], after: [] };
        runs(kid, {}, out);
        const depth = Number(value(under(list, "ilvl"), "val") ?? 0);
        const mark = list ? marked(value(under(list, "numId"), "val") ?? value(under(style.list, "numId"), "val"), depth) : undefined;
        if (out.runs.length || !out.after.length) found.push({ kind: "text", runs: out.runs, ...(level ? { level: Math.min(level, 6) } : {}), ...(mark === undefined ? {} : { mark, depth }) });
        found.push(...out.after);
      } else if (kid.name === "tbl") {
        found.push({
          kind: "table",
          rows: kid.kids.filter((row) => row.name === "tr").map((row) => row.kids.filter((cell) => cell.name === "tc").map((cell) => ({
            blocks: blocks(cell), span: Number(value(under(cell, "tcPr", "gridSpan"), "val") ?? 1),
            // A cell that goes on from the row above.
            more: under(cell, "tcPr", "vMerge") !== undefined && value(under(cell, "tcPr", "vMerge"), "val") !== "restart",
          }))),
        });
      } else if (["sdt", "sdtContent", "ins", "moveTo", "customXml", "smartTag"].includes(kid.name)) found.push(...blocks(kid));
    }
    return found;
  }
  return { kind: "word", blocks: body ? blocks(body) : [] };
}
