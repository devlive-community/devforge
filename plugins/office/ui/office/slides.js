// Slides as what is on them, in the order it is written: `{title, blocks, notes}` with the blocks
// of ./word.js. Where things stand on a slide is not kept.

import { all, parse, relations, under, value } from "./xml.js";

function paragraphs(body, refers) {
  return (body?.kids ?? []).filter((kid) => kid.name === "p").flatMap((p) => {
    const runs = p.kids.flatMap((run) => {
      if (run.name === "br") return [{ text: "\n" }];
      const text = under(run, "t")?.text;
      if (!text || !["r", "fld"].includes(run.name)) return [];
      const own = under(run, "rPr");
      const link = refers.get(value(under(own, "hlinkClick"), "id"));
      return [{ text, bold: own?.at.b === "1", italic: own?.at.i === "1", under: (own?.at.u ?? "none") !== "none", ...(link?.outside ? { link: link.target } : {}) }];
    });
    if (!runs.length) return [];
    const own = under(p, "pPr");
    return [{ kind: "text", runs, depth: Number(own?.at.lvl ?? 0), bare: under(own, "buNone") !== undefined }];
  });
}

async function slide(zip, name) {
  const refers = await relations(zip, name);
  const found = { title: "", blocks: [], notes: "" };
  const walk = (node) => {
    for (const kid of node?.kids ?? []) {
      if (kid.name === "sp") {
        const place = all(under(kid, "nvSpPr"), "ph")[0]?.at.type ?? (all(under(kid, "nvSpPr"), "ph").length ? "body" : null);
        if (["dt", "ftr", "sldNum"].includes(place)) continue;
        const words = paragraphs(under(kid, "txBody"), refers);
        if (place === "title" || place === "ctrTitle") found.title = words.map(({ runs }) => runs.map(({ text }) => text).join("")).join(" ");
        else found.blocks.push(...words.map(({ bare, ...one }) => (place === "body" && !bare ? { ...one, mark: "•" } : one)));
      } else if (kid.name === "pic") {
        const picture = refers.get(value(all(kid, "blip")[0], "embed"));
        if (picture && !picture.outside) found.blocks.push({ kind: "picture", part: picture.target, about: under(kid, "nvPicPr", "cNvPr")?.at.descr ?? "" });
      } else if (kid.name === "graphicFrame") {
        for (const table of all(kid, "tbl")) {
          found.blocks.push({ kind: "table", rows: table.kids.filter((row) => row.name === "tr").map((row) => row.kids.filter((cell) => cell.name === "tc" && cell.at.hMerge !== "1").map((cell) => ({ blocks: paragraphs(under(cell, "txBody"), refers), span: Number(cell.at.gridSpan ?? 1), more: cell.at.vMerge === "1" }))) });
        }
      } else if (kid.name === "grpSp") walk(kid);
      else if (kid.name === "AlternateContent") walk(kid.kids[0]);
    }
  };
  walk(under(parse(await zip.text(name)), "sld", "cSld", "spTree"));
  const notes = [...refers.values()].find((one) => one.type === "notesSlide");
  if (notes) {
    for (const shape of all(parse(await zip.text(notes.target)), "sp")) {
      if (all(shape, "ph")[0]?.at.type === "body") found.notes = paragraphs(under(shape, "txBody"), new Map()).map(({ runs }) => runs.map(({ text }) => text).join("")).join("\n");
    }
  }
  return found;
}

export async function readSlides(zip, main) {
  const refers = await relations(zip, main);
  const names = all(parse(await zip.text(main)), "sldId").map((one) => refers.get(one.at["r:id"])?.target).filter(Boolean);
  const slides = [];
  for (const name of names) slides.push(await slide(zip, name));
  return { kind: "slides", slides };
}
