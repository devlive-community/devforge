// How the marks plugins put on files (crates/app/devforge-desktop/src/file_decorations.rs) apply
// to a path: its own mark; else that of a folder mark above it (an untracked or ignored
// folder); else, for a folder holding marked changes, "contains changes".

export type DecorationKind = "added" | "modified" | "deleted" | "renamed" | "untracked" | "ignored" | "conflict";

export interface DecorationEntry {
  path: string;
  kind: DecorationKind;
  /** Stands for everything under the folder. */
  folder?: boolean;
  /** A message of the plugin. */
  tooltip?: string;
}

/** A mark as it applies to a path; `contains` for a folder that holds changes. */
export interface Decoration {
  kind: DecorationKind;
  plugin: string;
  tooltip?: string;
  contains?: boolean;
}

export interface DecorationIndex {
  exact: Map<string, Decoration>;
  /** Folder marks, deepest first. */
  folders: { path: string; decoration: Decoration }[];
  /** Folders holding a change, each mapped to the strongest change under it. */
  changed: Map<string, Decoration>;
}

/** Which mark wins when several apply. */
const RANK: Record<DecorationKind, number> = {
  conflict: 7,
  deleted: 6,
  added: 5,
  renamed: 4,
  modified: 3,
  untracked: 2,
  ignored: 1,
};

/** The kinds that make the folders above them "contain changes". */
const CHANGES = new Set<DecorationKind>(["added", "modified", "deleted", "renamed", "conflict"]);

/** `path` with `/` and without a trailing one. */
export function normalize(path: string): string {
  const slashed = path.replace(/\\/g, "/");
  return slashed.length > 1 ? slashed.replace(/\/+$/, "") : slashed;
}

function stronger(a: Decoration | undefined, b: Decoration): Decoration {
  return a && RANK[a.kind] >= RANK[b.kind] ? a : b;
}

/** The index of every plugin's marks (`sets`, by plugin) of a project at `root`. */
export function buildIndex(sets: Map<string, DecorationEntry[]>, root: string): DecorationIndex {
  const exact = new Map<string, Decoration>();
  const folders: { path: string; decoration: Decoration }[] = [];
  const changed = new Map<string, Decoration>();
  const top = normalize(root);
  for (const [plugin, entries] of sets) {
    for (const entry of entries) {
      const path = normalize(entry.path);
      const decoration: Decoration = entry.tooltip ? { kind: entry.kind, plugin, tooltip: entry.tooltip } : { kind: entry.kind, plugin };
      if (entry.folder) folders.push({ path, decoration });
      else exact.set(path, stronger(exact.get(path), decoration));
      if (!CHANGES.has(entry.kind)) continue;
      // Every folder above it, up to the project's.
      let at = path.lastIndexOf("/");
      while (at > 0) {
        const folder = path.slice(0, at);
        if (folder.length < top.length) break;
        changed.set(folder, stronger(changed.get(folder), { kind: entry.kind, plugin, contains: true }));
        at = folder.lastIndexOf("/");
      }
    }
  }
  folders.sort((a, b) => b.path.length - a.path.length);
  return { exact, folders, changed };
}

/** The mark that applies to `path`, if any. */
export function decorationOf(index: DecorationIndex, path: string): Decoration | null {
  const key = normalize(path);
  const own = index.exact.get(key);
  if (own) return own;
  const above = index.folders.find((f) => key === f.path || key.startsWith(`${f.path}/`));
  if (above) return above.decoration;
  const holding = index.changed.get(key);
  return holding ? { kind: "modified", plugin: holding.plugin, contains: true } : null;
}

/** The token classes that color a name with `decoration`. */
export function decorationClass(decoration: Decoration | null): string {
  if (!decoration) return "";
  if (decoration.contains) return "text-info";
  switch (decoration.kind) {
    case "added":
      return "text-success";
    case "modified":
    case "renamed":
      return "text-info";
    case "deleted":
      return "text-fg-subtle line-through";
    case "untracked":
      return "text-warning";
    case "ignored":
      return "text-fg-subtle";
    case "conflict":
      return "text-danger";
  }
}
