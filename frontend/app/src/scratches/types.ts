// The kinds of scratch files offered; any other ending can be typed.

export interface ScratchType {
  extension: string;
  name: string;
}

const TYPES: ScratchType[] = [
  ["txt", "Text"],
  ["md", "Markdown"],
  ["java", "Java"],
  ["sql", "SQL"],
  ["json", "JSON"],
  ["xml", "XML"],
  ["yaml", "YAML"],
  ["properties", "Properties"],
  ["http", "HTTP"],
  ["js", "JavaScript"],
  ["ts", "TypeScript"],
  ["html", "HTML"],
  ["css", "CSS"],
  ["py", "Python"],
  ["sh", "Shell"],
].map(([extension = "", name = ""]) => ({ extension, name }));

/** The kinds whose name or ending holds `query`; when no ending is just that, `query` as one. */
export function scratchTypes(query: string): ScratchType[] {
  const wanted = query.trim().replace(/^\./, "").toLowerCase();
  const found = TYPES.filter(({ extension, name }) => extension.includes(wanted) || name.toLowerCase().includes(wanted));
  const typed = /^[a-z0-9_-]{1,20}$/.test(wanted) && !TYPES.some(({ extension }) => extension === wanted);
  return typed ? [...found, { extension: wanted, name: `.${wanted}` }] : found;
}
