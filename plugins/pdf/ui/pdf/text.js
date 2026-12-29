// The text of a page from the pieces pdf.js gives (`{str, hasEOL}`), for reading and searching.

/** Radicals fonts often give in place of the characters that look the same. */
const RADICALS = Object.fromEntries(
  [..."⺠民⻁虎⻄西⻅见⻆角⻉贝⻋车⻓长⻔门⻘青⻚页⻛风⻜飞⻝食⻢马⻣骨⻤鬼⻥鱼⻦鸟⻨麦⻩黄⻬齐⻮齿⻰龙⻳龟"].flatMap((char, i, all) => (i % 2 ? [] : [[char, all[i + 1]]])),
);

/** `text` with the letters it means: no radicals for characters, no ligatures. */
export const clean = (text) => text.replace(/[\u2e80-\u2fd5\ufb00-\ufb06]/g, (char) => RADICALS[char] ?? char.normalize("NFKC"));

const pieces = (items) => items.filter((item) => typeof item.str === "string");

/** The text of a page, line by line. */
export function pageText(items) {
  return clean(pieces(items).map(({ str, hasEOL }) => str + (hasEOL ? "\n" : "")).join(""))
    .replace(/[^\S\n]+\n/g, "\n")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}

/**
 * What a page is searched in: its letters without spaces, since lines break anywhere, and where
 * each is, as `[piece, place in the piece]`.
 */
export function lettersOf(items) {
  let text = "";
  const places = [];
  pieces(items).forEach(({ str }, piece) => {
    for (let at = 0; at < str.length; at += 1) {
      for (const letter of clean(str[at]).toLowerCase()) {
        if (/\s/.test(letter)) continue;
        for (let i = 0; i < letter.length; i += 1) places.push([piece, at]);
        text += letter;
      }
    }
  });
  return { text, places };
}

/** Where `wanted` is in a page's letters: the pieces and places of the first and last letter. */
export function find({ text, places }, wanted) {
  const letters = clean(wanted).toLowerCase().replace(/\s+/g, "");
  const found = [];
  if (!letters) return found;
  for (let at = text.indexOf(letters); at !== -1; at = text.indexOf(letters, at + letters.length)) {
    found.push({ from: places[at], to: places[at + letters.length - 1] });
  }
  return found;
}
