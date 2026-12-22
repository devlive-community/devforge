// What compilers complain about in the output of a run, found by the patterns plugins declare
// (crates/app/devforge-desktop/src/console_filters.rs). Pure, so it can be tested without a page.

import type { Piece } from "./ansi.ts";
import { keyOf, type Link, type Place, type Target } from "./links.ts";

export interface Problem {
  /** Tells one problem from another. */
  key: string;
  severity: "error" | "warning";
  message: string;
  place: Place;
  /** From 1. */
  line: number;
  column: number;
  target: Target;
}

/** Problems listed at most. */
export const MOST_PROBLEMS = 1_000;

/** The problems `blocks` of output name, errors first; one told twice is listed once. */
export function problemsOf(blocks: readonly { pieces: readonly Piece[] }[], find: (pieces: readonly Piece[]) => Link[]): Problem[] {
  const found = new Map<string, Problem>();
  for (const { pieces } of blocks) {
    for (const { target } of find(pieces)) {
      if (target.kind !== "place" || !target.problem) continue;
      const { place, line, column, problem } = target;
      const key = [keyOf(place), line, column, problem.message].join("\n");
      if (!found.has(key)) found.set(key, { key, ...problem, place, line, column, target });
    }
  }
  const all = [...found.values()];
  return [...all.filter((p) => p.severity === "error"), ...all.filter((p) => p.severity === "warning")].slice(0, MOST_PROBLEMS);
}

/** The name of the file at `place`. */
export function fileName(place: Place): string {
  return place.file.split(/[\\/]/).pop() ?? place.file;
}
