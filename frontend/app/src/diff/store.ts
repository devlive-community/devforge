// The diff dialog of this window: what a plugin asked to compare.

import { create } from "zustand";

/** One side of a comparison: what it is (shown above it) and its text. */
export interface DiffSide {
  title: string;
  text: string;
}

/** Two texts to compare: the left one as it was, the right one as it is. */
export interface DiffRequest {
  title: string;
  left: DiffSide;
  right: DiffSide;
}

export const useDiff = create<{ shown: DiffRequest | null }>()(() => ({ shown: null }));

function side(value: unknown): DiffSide | null {
  const given = value as Partial<DiffSide> | null;
  if (!given || typeof given.text !== "string") return null;
  return { title: typeof given.title === "string" ? given.title : "", text: given.text };
}

/** Checks what a plugin passed: `null` when it is not a comparison. */
export function diffRequest(value: unknown): DiffRequest | null {
  const given = value as Partial<Record<keyof DiffRequest, unknown>> | null;
  if (!given || typeof given !== "object") return null;
  const left = side(given.left);
  const right = side(given.right);
  if (!left || !right) return null;
  return { title: typeof given.title === "string" ? given.title : "", left, right };
}

/** Shows the comparison; throws `diff.invalid` when `value` is not one. */
export function showDiff(value: unknown): void {
  const request = diffRequest(value);
  if (!request) throw Object.assign(new Error("diff.invalid"), { code: "diff.invalid" });
  useDiff.setState({ shown: request });
}

export function closeDiff(): void {
  useDiff.setState({ shown: null });
}
