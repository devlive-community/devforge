// Where the pages of a document are, one below the other.

export const GAP = 12;
/** CSS pixels of a point. */
export const POINT = 96 / 72;

/** The top of each page and the height of all, for pages of `sizes` (points) at `scale`. */
export function placed(sizes, scale) {
  const tops = [];
  let height = GAP;
  for (const [, tall] of sizes) {
    tops.push(height);
    height += tall * scale + GAP;
  }
  return { tops, height };
}

/** The page at `y`, counted from 0. */
export function pageAt(tops, y) {
  let low = 0;
  let high = tops.length - 1;
  while (low < high) {
    const middle = Math.ceil((low + high) / 2);
    if (tops[middle] <= y) low = middle;
    else high = middle - 1;
  }
  return low;
}

export const ZOOMS = [0.25, 0.5, 0.67, 0.75, 0.9, 1, 1.1, 1.25, 1.5, 2, 3, 4];

/** The next step from `zoom`, larger or smaller. */
export function stepped(zoom, larger) {
  return larger ? (ZOOMS.find((one) => one > zoom + 0.005) ?? ZOOMS.at(-1)) : (ZOOMS.findLast((one) => one < zoom - 0.005) ?? ZOOMS[0]);
}

/** The pixels of a canvas for a page: sharp, but no more than a browser can draw. */
export function density(width, height, ratio) {
  return Math.min(ratio, Math.sqrt(16_000_000 / (width * height)), 8192 / Math.max(width, height));
}
