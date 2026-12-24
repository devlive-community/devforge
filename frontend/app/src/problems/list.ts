// The problems of a project as their window lists them.

export type Severity = "error" | "warning" | "info" | "hint";
/** What the list can be narrowed to; hints go with the information. */
export type Level = "error" | "warning" | "info";

export interface Problem {
  /** Zero-based, as the places in the line (UTF-16). */
  line: number;
  from: number;
  to: number;
  severity: Severity;
  message?: string;
  plugin?: string;
  key?: string;
  params?: Record<string, unknown>;
}

export interface FileProblems {
  path: string;
  relative: string;
  problems: Problem[];
}

export const levelOf = (severity: Severity): Level => (severity === "hint" ? "info" : severity);

export function countLevels(files: readonly FileProblems[]): Record<Level, number> {
  const counts = { error: 0, warning: 0, info: 0 };
  for (const file of files) for (const problem of file.problems) counts[levelOf(problem.severity)]++;
  return counts;
}

/** `files` by path with the problems of `levels` whose words or file hold `query`. */
export function narrow(files: readonly FileProblems[], levels: ReadonlySet<Level>, query: string, words: (problem: Problem) => string): FileProblems[] {
  const wanted = query.trim().toLowerCase();
  return files
    .map((file) => {
      const whole = file.relative.toLowerCase().includes(wanted);
      return { ...file, problems: file.problems.filter((p) => levels.has(levelOf(p.severity)) && (whole || words(p).toLowerCase().includes(wanted))) };
    })
    .filter((file) => file.problems.length > 0)
    .sort((a, b) => (a.relative < b.relative ? -1 : 1));
}
