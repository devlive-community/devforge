// What the Scripts window shows, apart from how.

/** The rows on screen: each file, and under an open one what it offers that has `filter` in it. */
export function rowsOf(files, closed, filter) {
  const wanted = filter.trim().toLowerCase();
  const rows = [];
  for (const file of files) {
    const fits = (entry) => [entry.name, entry.about, entry.command].some((text) => text && text.toLowerCase().includes(wanted));
    const entries = wanted === "" ? file.entries : file.entries.filter(fits);
    if (entries.length === 0) continue;
    // What is looked for is not kept behind a closed file.
    const open = wanted !== "" || !closed.has(file.path);
    rows.push({ id: file.path, file, open });
    if (open) for (const entry of entries) rows.push({ id: `${file.path}#${entry.name}`, file, entry });
  }
  return rows;
}

/** The arguments in `text`, at blanks outside of quotes; `null` while a quote is open. */
export function split(text) {
  const found = [];
  let word = null;
  let quote = null;
  for (const c of text) {
    if (quote) {
      if (c === quote) quote = null;
      else word += c;
    } else if (c === '"' || c === "'") {
      quote = c;
      word ??= "";
    } else if (/\s/.test(c)) {
      if (word !== null) found.push(word);
      word = null;
    } else word = (word ?? "") + c;
  }
  if (quote) return null;
  if (word !== null) found.push(word);
  return found;
}
