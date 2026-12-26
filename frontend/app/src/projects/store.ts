// The projects in this window (crates/app/devforge-desktop/src/window_projects.rs).

import { toast } from "@devforge/ui";
import { create } from "zustand";

import type { ProjectInfo } from "../boot.ts";
import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";

export interface ProjectPage {
  label: string;
  project: ProjectInfo;
  /** Whether the window was opened for it. */
  main: boolean;
}

export interface WindowProjects {
  pages: ProjectPage[];
  /** The label of the one shown. */
  active: string;
}

export const useWindowProjects = create<WindowProjects>()(() => ({ pages: [], active: "" }));

let asked = 0;

async function refresh(): Promise<void> {
  const mine = ++asked;
  const answer = await (await core())?.request<WindowProjects>("windowProjects/list");
  // One asked for later knows better.
  if (answer && mine === asked) useWindowProjects.setState(answer);
}

/** Loads the projects of this window and follows them. */
export async function connectWindowProjects(): Promise<void> {
  const again = () => void refresh().catch((reason: unknown) => console.warn("loading the window's projects failed", reason));
  (await core())?.subscribe("windowProjects/changed", again);
  again();
}

async function ask(method: string, params: unknown): Promise<void> {
  try {
    await (await core())?.request(`windowProjects/${method}`, params);
  } catch (reason) {
    toast({ title: errorText(reason), tone: "danger" });
  }
}

/** Adds the project at `path`, or one the user chooses. */
export const addProject = (path?: string) => ask("add", path === undefined ? {} : { path });
export const selectProject = (label: string) => ask("select", { label });
export const removeProject = (label: string) => ask("remove", { label });
