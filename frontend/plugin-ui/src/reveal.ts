// Revealing a file in the trees that show files: a tree with `reveal` (the field of its items
// that holds a file path) opens the folders down to the file and selects it.

import type { Item } from "./types.ts";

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

/** What the title bar of the window can do with a tree that shows files. */
export interface FileTree {
  /** Opens the selected folder and those in it, or the first level when none is selected. */
  expand(): void;
  /** Closes every folder. */
  collapse(): void;
  /** The item selected, if any. */
  selected(): Item | null;
}

let shown: FileTree | null = null;

/** The tree that shows the project's files now, if one does. */
export const fileTree = (): FileTree | null => shown;

/** Says `tree` is on screen; returns how to take it back. */
export function showTree(tree: FileTree): () => void {
  shown = tree;
  return () => {
    if (shown === tree) shown = null;
  };
}
