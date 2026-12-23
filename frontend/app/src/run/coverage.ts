// How much of the code a run went through, put together for the coverage list. Pure, so it can
// be tested without a page.

/** A source file of the report (`coverage/get`): how many of its lines ran. */
export interface FileCoverage {
  path: string;
  covered: number;
  partly: number;
  missed: number;
}

/** The window's latest report. */
export interface CoverageReport {
  /** Null for a run before the project was opened. */
  execution: number | null;
  name: string;
  files: FileCoverage[];
}

export interface Share {
  /** Lines of which at least a part ran. */
  ran: number;
  lines: number;
  /** Rounded down, so that 100 means every line. */
  percent: number;
}

export function shareOf(files: readonly FileCoverage[]): Share {
  const ran = files.reduce((sum, file) => sum + file.covered + file.partly, 0);
  const lines = files.reduce((sum, file) => sum + file.covered + file.partly + file.missed, 0);
  return { ran, lines, percent: lines === 0 ? 0 : Math.floor((ran * 100) / lines) };
}

export interface CoverageRow {
  path: string;
  name: string;
  /** Its folder, without what all files share. */
  folder: string;
  share: Share;
}

/** The files: those the run reached first, and of these the ones that miss the most lines. */
export function coverageRows(files: readonly FileCoverage[]): CoverageRow[] {
  const split = files.map((file) => ({ file, parts: file.path.split(/[\\/]/) }));
  const shared = split.reduce((least, { parts }) => {
    const first = split[0]!.parts;
    let same = 0;
    while (same < Math.min(least, parts.length - 1) && parts[same] === first[same]) same++;
    return same;
  }, Number.POSITIVE_INFINITY);
  return split
    .map(({ file, parts }) => ({
      path: file.path,
      name: parts[parts.length - 1]!,
      folder: parts.slice(shared, -1).join("/"),
      share: shareOf([file]),
    }))
    .sort(
      (a, b) =>
        Number(b.share.ran > 0) - Number(a.share.ran > 0) ||
        b.share.lines - b.share.ran - (a.share.lines - a.share.ran) ||
        (a.path < b.path ? -1 : 1),
    );
}
