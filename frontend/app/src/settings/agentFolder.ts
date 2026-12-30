// The project's folder the agent reads its commands, skills and memory from.

/** One of the agent's rules, commands, skills, agents or things it remembers. */
export interface Extra {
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

/** What the core answers to `aiAgent/extras`. */
export interface Extras {
  /** Where new ones go. */
  folder: string | null;
  items: Extra[];
  /** Folders of other agents in the project that have some and are not looked at. */
  elsewhere: { folder: string; count: number }[];
  /** The files of the agents that may change files, of every project. */
  changing: string[];
  /** The files of those that are turned off, of every project. */
  off: string[];
}
