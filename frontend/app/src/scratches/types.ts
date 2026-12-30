// The kinds of scratch files offered: plain text and the languages plugins declare; any other
// ending can be typed.
import type { DeclaredLanguage } from "../languages.ts";

export interface ScratchType {
  extension: string;
  name: string;
}

/** The kinds whose name or ending holds `query`; when no ending is just that, `query` as one. */
export function scratchTypes(query: string, languages: readonly DeclaredLanguage[]): ScratchType[] {
  const wanted = query.trim().replace(/^\./, "").toLowerCase();
  const types = [
    { extension: "txt", name: "Text" },
    // Those that are only a file name, such as `.gitignore`, make no scratch file.
    ...languages.flatMap(({ name, extensions: [first] }) => (first ? [{ extension: first.slice(1), name }] : [])),
  ];
  const found = types.filter(({ extension, name }) => extension.includes(wanted) || name.toLowerCase().includes(wanted));
  const typed = /^[a-z0-9_-]{1,20}$/.test(wanted) && !types.some(({ extension }) => extension === wanted);
  return typed ? [...found, { extension: wanted, name: `.${wanted}` }] : found;
}
