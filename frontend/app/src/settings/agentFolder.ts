// The project's folder the agent reads its commands, skills and memory from.

/** Something in the user's own folder, for every project. */
export interface PersonalItem {
  part: "rules" | "command" | "skill" | "agent" | "memory";
  name: string;
  description: string;
  path: string;
}

/** What the core answers to `aiAgent/personal`. */
export interface PersonalLook {
  /** The folder as it is used, or null when what was typed is no full path. */
  folder: string | null;
  exists: boolean;
  items: PersonalItem[];
  /** The folders of other agents this computer has. */
  choices: string[];
}

/** What the core answers to `aiAgent/folder`. */
export interface FolderLook {
  /** The folder as it is used, or null when what was typed is no folder of a project. */
  folder: string | null;
  exists: boolean;
  commands: number;
  skills: number;
  agents: number;
  memory: number;
  choices: { value: string; exists: boolean }[];
}
