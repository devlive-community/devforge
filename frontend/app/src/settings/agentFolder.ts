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
