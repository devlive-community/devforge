// How the user opens files of a kind (`editor.fileTypes`; crates/app/devforge-desktop/src/file_types.rs).

/** "text", "bytes", "system", or the ending of the files they are treated as (".json"). */
export type Way = string;

/** What the kind of the file at `path` is called: its ending, or its whole name without one. */
export function kindOf(path: string): string {
  const name = (path.split(/[\\/]/).pop() ?? path).toLowerCase();
  const at = name.lastIndexOf(".");
  return at > 0 && at + 1 < name.length ? name.slice(at) : name;
}

/** The choices the setting `value` holds. */
export function waysOf(value: unknown): Record<string, Way> {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return {};
  return Object.fromEntries(Object.entries(value).filter((entry): entry is [string, string] => typeof entry[1] === "string"));
}

/** How the user opens files such as the one at `path`, if they chose. */
export function wayFor(value: unknown, path: string): Way | null {
  const kind = kindOf(path);
  return Object.entries(waysOf(value)).find(([key]) => key.toLowerCase() === kind)?.[1] ?? null;
}

/** The path by which to tell what shows the file at `path`. */
export function treatedPath(value: unknown, path: string): string {
  const way = wayFor(value, path);
  if (way === null || way === "system") return path;
  // Of no kind at all: only what shows any bytes takes it.
  if (way === "bytes") return "";
  return path.replace(/\.[^.\\/]*$/, "") + (way === "text" ? ".txt" : way);
}
