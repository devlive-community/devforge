// The texts copied lately, the latest first.

/** The most texts that are kept. */
const MOST = 50;
/** Longer texts are not kept. */
const LONGEST = 1_000_000;

/** `history` after `text` was copied: a text copied again moves to the top. */
export function remembered(history: readonly string[], text: string): readonly string[] {
  if (text.trim() === "" || text.length > LONGEST || history[0] === text) return history;
  return [text, ...history.filter((other) => other !== text)].slice(0, MOST);
}

/** The history of two pages as one: `own` first, then what only the other had. */
export function joined(own: readonly string[], other: readonly string[]): readonly string[] {
  return [...new Set([...own, ...other])].slice(0, MOST);
}

/** The texts with every word of `query`, in any case. */
export function matching(history: readonly string[], query: string): readonly string[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return history;
  return history.filter((text) => {
    const lower = text.toLowerCase();
    return words.every((word) => lower.includes(word));
  });
}

/** The first line of `text` that says something, and how many lines there are. */
export function summary(text: string): { line: string; lines: number } {
  const lines = text.replace(/\r?\n$/, "").split(/\r?\n/);
  return { line: (lines.find((line) => line.trim() !== "") ?? "").trim().slice(0, 200), lines: lines.length };
}
