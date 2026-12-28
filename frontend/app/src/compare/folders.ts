// What differs between two folders, and what of it is shown.

import { create } from "zustand";

/** A file that is not the same in both folders: its size where it is there. */
export interface FolderEntry {
  path: string;
  left?: number;
  right?: number;
}

export interface FolderResult {
  entries: FolderEntry[];
  compared: number;
  truncated: boolean;
}

export type Side = "left" | "right";
export type Kind = "changed" | Side;

/** The two folders being compared; null when none are. */
export const useFolders = create<{ left: string; right: string } | { left: null; right: null }>()(() => ({ left: null, right: null }));

export const closeFolders = () => useFolders.setState({ left: null, right: null });

/** Whether it is in both folders, or in which one only. */
export const kindOf = (entry: FolderEntry): Kind => (entry.left === undefined ? "right" : entry.right === undefined ? "left" : "changed");

export function shownEntries(entries: FolderEntry[], kind: Kind | "any", query: string): FolderEntry[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return entries.filter((entry) => {
    const path = entry.path.toLowerCase();
    return (kind === "any" || kindOf(entry) === kind) && words.every((word) => path.includes(word));
  });
}

/** What copying `entries` to `to` does: the files the other side has, and how many are replaced. */
export function copyOf(entries: FolderEntry[], to: Side): { paths: string[]; replaced: number } {
  const from = to === "left" ? "right" : "left";
  const copied = entries.filter((entry) => entry[from] !== undefined);
  return { paths: copied.map((entry) => entry.path), replaced: copied.filter((entry) => entry[to] !== undefined).length };
}

/** `path`, which has `/`, in `folder`, whose separator is the system's. */
export function fileIn(folder: string, path: string): string {
  const separator = folder.includes("\\") ? "\\" : "/";
  return `${folder.replace(/[\\/]$/, "")}${separator}${path.replaceAll("/", separator)}`;
}
