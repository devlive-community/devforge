// Where the links and pictures of a Markdown document lead.

export const isMarkdown = (path: string) => /\.(md|markdown|mdown|mkd)$/i.test(path);

/**
 * The path of `address` in the document at `path`: relative to its folder, or to the project's
 * for one starting with `/`. Null for an address of the web or of another kind.
 */
export function pathFrom(path: string, project: string, address: string): string | null {
  if (/^([a-z][a-z0-9+.-]*:|\/\/|\\|#)/i.test(address) || address === "") return null;
  let wanted = address.replace(/[?#].*$/, "");
  try {
    wanted = decodeURIComponent(wanted);
  } catch {
    // A `%` that encodes nothing is part of the name.
  }
  const slashed = (text: string) => text.replace(/\\/g, "/");
  const from = wanted.startsWith("/") ? slashed(project) : slashed(path).replace(/\/[^/]*$/, "");
  // What stands before the first name: `/`, `//` of a share, or nothing before `C:`.
  const start = /^\/*/.exec(from)?.[0] ?? "";
  const parts: string[] = [];
  for (const part of `${from}/${slashed(wanted)}`.split("/")) {
    if (part === "..") parts.pop();
    else if (part !== "" && part !== ".") parts.push(part);
  }
  return start + parts.join("/");
}
