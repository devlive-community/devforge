// Three-way merge of lines: what two versions of a text (`ours` and `theirs`) changed from the
// one both came from (`base`), as regions in order. A region only one side changed, or both
// changed alike, merges by itself; one both changed differently is a conflict.

/** A stretch of lines: from `from` up to (not including) `to`, counted from 0. */
export interface LineRange {
  from: number;
  to: number;
}

/** One part of `base` replaced in the other text: lines `a` of base became lines `b`. */
export interface Hunk {
  a: LineRange;
  b: LineRange;
}

/** How a region merges. */
export type RegionKind = "same" | "ours" | "theirs" | "both" | "conflict";

/** A region of the merge, with the lines it covers in each text. */
export interface Region {
  kind: RegionKind;
  base: LineRange;
  ours: LineRange;
  theirs: LineRange;
}

/**
 * The lines of `text`, each with its line break, so joining them gives the text back; a text
 * not ending in a line break has a last line without one.
 */
export function splitLines(text: string): string[] {
  const lines: string[] = [];
  let start = 0;
  for (let i = 0; i < text.length; i++) {
    if (text.charCodeAt(i) === 10) {
      lines.push(text.slice(start, i + 1));
      start = i + 1;
    }
  }
  if (start < text.length) lines.push(text.slice(start));
  return lines;
}

/** The parts of `a` replaced to make `b`, in order: Myers' shortest edit, by line. */
export function diffLines(a: readonly string[], b: readonly string[]): Hunk[] {
  // Common start and end first: most edits are small.
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) start++;
  let endA = a.length;
  let endB = b.length;
  while (endA > start && endB > start && a[endA - 1] === b[endB - 1]) {
    endA--;
    endB--;
  }
  const n = endA - start;
  const m = endB - start;
  if (n === 0 && m === 0) return [];
  if (n === 0 || m === 0) return [{ a: { from: start, to: endA }, b: { from: start, to: endB } }];
  const max = n + m;
  const offset = max + 1;
  const v = new Int32Array(2 * max + 3);
  const trace: Int32Array[] = [];
  let found = -1;
  for (let d = 0; d <= max && found < 0; d++) {
    trace.push(v.slice());
    for (let k = -d; k <= d; k += 2) {
      let x = k === -d || (k !== d && v[offset + k - 1]! < v[offset + k + 1]!) ? v[offset + k + 1]! : v[offset + k - 1]! + 1;
      let y = x - k;
      while (x < n && y < m && a[start + x] === b[start + y]) {
        x++;
        y++;
      }
      v[offset + k] = x;
      if (x >= n && y >= m) {
        found = d;
        break;
      }
    }
  }
  // Walk back through the trace for the path, as pairs of matching lines.
  const matches: [number, number][] = [];
  let x = n;
  let y = m;
  for (let d = found; d > 0; d--) {
    const before = trace[d]!;
    const k = x - y;
    const prevK = k === -d || (k !== d && before[offset + k - 1]! < before[offset + k + 1]!) ? k + 1 : k - 1;
    const prevX = before[offset + prevK]!;
    const prevY = prevX - prevK;
    while (x > prevX && y > prevY) {
      x--;
      y--;
      matches.push([x, y]);
    }
    x = prevX;
    y = prevY;
  }
  while (x > 0 && y > 0) {
    x--;
    y--;
    matches.push([x, y]);
  }
  matches.reverse();
  const hunks: Hunk[] = [];
  let ai = 0;
  let bi = 0;
  for (const [mx, my] of [...matches, [n, m] as [number, number]]) {
    if (mx > ai || my > bi) hunks.push({ a: { from: start + ai, to: start + mx }, b: { from: start + bi, to: start + my } });
    ai = mx + 1;
    bi = my + 1;
  }
  return hunks;
}

function sameLines(a: readonly string[], ra: LineRange, b: readonly string[], rb: LineRange): boolean {
  if (ra.to - ra.from !== rb.to - rb.from) return false;
  for (let i = 0; i < ra.to - ra.from; i++) if (a[ra.from + i] !== b[rb.from + i]) return false;
  return true;
}

/** The regions of merging `ours` and `theirs` (both made from `base`), as lines. */
export function merge3(base: readonly string[], ours: readonly string[], theirs: readonly string[]): Region[] {
  const changes = [
    ...diffLines(base, ours).map((hunk) => ({ side: 0, hunk })),
    ...diffLines(base, theirs).map((hunk) => ({ side: 1, hunk })),
  ].sort((p, q) => p.hunk.a.from - q.hunk.a.from || p.hunk.a.to - q.hunk.a.to);
  const regions: Region[] = [];
  // Where each text is up to, and the offset of each side from base outside its hunks.
  let at = 0;
  const shift = [0, 0];
  const push = (region: Region) => {
    if (region.base.from === region.base.to && region.ours.from === region.ours.to && region.theirs.from === region.theirs.to) return;
    regions.push(region);
  };
  let i = 0;
  while (i < changes.length) {
    // Join the hunks that touch or overlap in base: they are one region.
    const group = [changes[i]!];
    let from = changes[i]!.hunk.a.from;
    let to = changes[i]!.hunk.a.to;
    i++;
    while (i < changes.length) {
      const next = changes[i]!.hunk.a;
      // Hunks meeting at one point of base only join when both insert there or one touches
      // the other's lines; distinct stretches stay apart.
      const touches = next.from < to || (next.from === to && (next.from === next.to || from === to));
      if (!touches) break;
      to = Math.max(to, next.to);
      group.push(changes[i]!);
      i++;
    }
    if (from > at) {
      push({
        kind: "same",
        base: { from: at, to: from },
        ours: { from: at + shift[0]!, to: from + shift[0]! },
        theirs: { from: at + shift[1]!, to: from + shift[1]! },
      });
    }
    // Each side's lines for base [from, to): its hunks in the group, stretched to the region.
    const range = (side: number): LineRange => {
      const own = group.filter((c) => c.side === side).map((c) => c.hunk);
      if (own.length === 0) return { from: from + shift[side]!, to: to + shift[side]! };
      const first = own[0]!;
      const last = own[own.length - 1]!;
      return { from: first.b.from - (first.a.from - from), to: last.b.to + (to - last.a.to) };
    };
    const oursRange = range(0);
    const theirsRange = range(1);
    const sides = new Set(group.map((c) => c.side));
    let kind: RegionKind;
    if (sides.size === 1) kind = sides.has(0) ? "ours" : "theirs";
    else if (sameLines(ours, oursRange, theirs, theirsRange)) kind = "both";
    else kind = "conflict";
    push({ kind, base: { from, to }, ours: oursRange, theirs: theirsRange });
    shift[0] = oursRange.to - to;
    shift[1] = theirsRange.to - to;
    at = to;
  }
  if (at < base.length || ours.length > at + shift[0]! || theirs.length > at + shift[1]!) {
    push({
      kind: "same",
      base: { from: at, to: base.length },
      ours: { from: at + shift[0]!, to: ours.length },
      theirs: { from: at + shift[1]!, to: theirs.length },
    });
  }
  return regions;
}

/** The text of `range` in `lines`. */
export function linesText(lines: readonly string[], range: LineRange): string {
  return lines.slice(range.from, range.to).join("");
}
