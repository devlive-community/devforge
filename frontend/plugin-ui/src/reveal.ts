// Revealing a file in the trees that show files: a tree with `reveal` (the field of its items
// that holds a file path) opens the folders down to the file and selects it.

/** Whether `path` lies under the folder `folder`. */
export function isWithin(path: string, folder: string): boolean {
  if (folder === "" || path.length <= folder.length || !path.startsWith(folder)) return false;
  const next = path[folder.length];
  return next === "/" || next === "\\" || folder.endsWith("/") || folder.endsWith("\\");
}

type Revealer = (path: string) => Promise<boolean>;

const revealers = new Set<Revealer>();
/** A request no tree has answered yet, for the tree about to be shown. */
let pending: string | null = null;

/** Asks the trees that show files to reveal `path`. */
export function revealPath(path: string): void {
  pending = path;
  for (const reveal of revealers) {
    void reveal(path).then((found) => {
      if (found && pending === path) pending = null;
    });
  }
}

/** Lets `reveal` answer requests, the one waiting first; returns how to stop. */
export function onReveal(reveal: Revealer): () => void {
  revealers.add(reveal);
  const waiting = pending;
  if (waiting !== null) {
    void reveal(waiting).then((found) => {
      if (found && pending === waiting) pending = null;
    });
  }
  return () => revealers.delete(reveal);
}
