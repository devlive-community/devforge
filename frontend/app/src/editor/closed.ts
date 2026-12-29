// The files whose tabs were closed in this window, so that they can be opened again.

export interface ClosedFile {
  path: string;
  /** The cursor's line, counted from 0, when its editor was on screen. */
  line?: number;
}

/** How many are remembered. */
const LIMIT = 50;

/** `closed` with `file` as the one closed last; a file is in it once. */
export function remember(closed: readonly ClosedFile[], file: ClosedFile): ClosedFile[] {
  return [...closed.filter((other) => other.path !== file.path), file].slice(-LIMIT);
}

/** The file closed last that is not `open`, and the ones closed before it. */
export function takeLast(closed: readonly ClosedFile[], open: ReadonlySet<string>): { file: ClosedFile | undefined; rest: ClosedFile[] } {
  const rest = [...closed];
  while (rest.length > 0) {
    const file = rest.pop();
    if (file && !open.has(file.path)) return { file, rest };
  }
  return { file: undefined, rest };
}
