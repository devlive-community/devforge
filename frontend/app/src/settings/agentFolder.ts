// The project's folder the agent reads its commands, skills and memory from.

/** What the core answers to `aiAgent/folder`. */
export interface FolderLook {
  /** The folder as it is used, or null when what was typed is no folder of a project. */
  folder: string | null;
  exists: boolean;
  commands: number;
  skills: number;
  memory: number;
  choices: { value: string; exists: boolean }[];
}

/** The path of `picked` relative to the project at `root`, or null when it is not inside it. */
export function insideOf(root: string, picked: string): string | null {
  const plain = (path: string) => path.replaceAll("\\", "/").replace(/\/+$/, "");
  const [base, path] = [plain(root), plain(picked)];
  return path.startsWith(`${base}/`) ? path.slice(base.length + 1) : null;
}
