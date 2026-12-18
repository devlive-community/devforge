// The merge dialog of this window: what a plugin asked to merge, and how the user's answer goes
// back to it.

import { create } from "zustand";

/** One version of a merge: what it is (shown above it) and its text. */
export interface MergeSide {
  title: string;
  text: string;
}

/** Two versions to merge and the one both came from. */
export interface MergeRequest {
  title: string;
  ours: MergeSide;
  base: MergeSide;
  theirs: MergeSide;
}

interface Shown {
  request: MergeRequest;
  /** Answers the plugin: the merged text, or null when the user cancelled. */
  answer: (text: string | null) => void;
}

export const useMerge = create<{ shown: Shown | null }>()(() => ({ shown: null }));

function side(value: unknown): MergeSide | null {
  const given = value as Partial<MergeSide> | null;
  if (!given || typeof given.text !== "string") return null;
  return { title: typeof given.title === "string" ? given.title : "", text: given.text };
}

/** Checks what a plugin passed: `null` when it is not a merge. */
export function mergeRequest(value: unknown): MergeRequest | null {
  const given = value as Partial<Record<keyof MergeRequest, unknown>> | null;
  if (!given || typeof given !== "object") return null;
  const ours = side(given.ours);
  const base = side(given.base);
  const theirs = side(given.theirs);
  if (!ours || !base || !theirs) return null;
  return { title: typeof given.title === "string" ? given.title : "", ours, base, theirs };
}

/**
 * Shows the merge and resolves with the text the user applied, or null when they cancelled
 * (or another merge replaced this one). Rejects with `merge.invalid` when `value` is not one.
 */
export function showMerge(value: unknown): Promise<string | null> {
  const request = mergeRequest(value);
  if (!request) return Promise.reject(Object.assign(new Error("merge.invalid"), { code: "merge.invalid" }));
  return new Promise((resolve) => {
    useMerge.getState().shown?.answer(null);
    useMerge.setState({ shown: { request, answer: resolve } });
  });
}

/** Closes the merge, answering `text` (null: cancelled). */
export function finishMerge(text: string | null): void {
  const shown = useMerge.getState().shown;
  useMerge.setState({ shown: null });
  shown?.answer(text);
}
