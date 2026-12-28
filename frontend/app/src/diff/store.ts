// The diff dialog of this window: what a plugin asked to compare.

import { create } from "zustand";

/** A picture: its media type and what it holds, in base64. */
export interface DiffPicture {
  type: string;
  data: string;
}

/** One side of a comparison: what it is (shown above it) and its text. */
export interface DiffSide {
  title: string;
  text: string;
}

/** A side that is a picture; null where there was or is none. */
export interface PictureSide {
  title: string;
  picture: DiffPicture | null;
}

/** Two texts or two pictures to compare: the left one as it was, the right one as it is. */
export type DiffRequest = { title: string } & ({ left: DiffSide; right: DiffSide } | { left: PictureSide; right: PictureSide });

export const useDiff = create<{ shown: DiffRequest | null }>()(() => ({ shown: null }));

function side(value: unknown): DiffSide | null {
  const given = value as Partial<DiffSide> | null;
  if (!given || typeof given.text !== "string") return null;
  return { title: typeof given.title === "string" ? given.title : "", text: given.text };
}

function pictureSide(value: unknown): PictureSide | null {
  const given = value as { title?: unknown; picture?: Partial<DiffPicture> | null } | null;
  if (!given || given.picture === undefined) return null;
  const { picture } = given;
  const fits = picture === null || (/^image\/[\w.+-]+$/.test(String(picture.type)) && /^[\w+/=]*$/.test(String(picture.data)));
  if (!fits) return null;
  return { title: typeof given.title === "string" ? given.title : "", picture: picture as DiffPicture | null };
}

/** Checks what a plugin passed: `null` when it is not a comparison. */
export function diffRequest(value: unknown): DiffRequest | null {
  const given = value as Partial<Record<keyof DiffRequest, unknown>> | null;
  if (!given || typeof given !== "object") return null;
  const title = typeof given.title === "string" ? given.title : "";
  const [left, right] = [side(given.left), side(given.right)];
  if (left && right) return { title, left, right };
  const [before, after] = [pictureSide(given.left), pictureSide(given.right)];
  return before && after && (before.picture || after.picture) ? { title, left: before, right: after } : null;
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
