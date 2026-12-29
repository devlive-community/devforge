// What other parts of the IDE hand to the Agent's composer, which takes it once it is shown.

import { create } from "zustand";

import { useWorkbench } from "../workbench/store.ts";
import { openToolWindow } from "../workbench/openToolWindow.ts";
import { within } from "./fileNames.ts";
import { workspace } from "./host.ts";

export interface Handover {
  /** Attached to the next message: pictures, and texts of up to 256 KiB. */
  files?: File[];
  /** A file of the project, which the message mentions. */
  path?: string;
}

export const useHandover = create<{ waiting: Handover[] }>()(() => ({ waiting: [] }));

/** Hands `given` over and shows the Agent; false, with nothing done, where that cannot be. */
export function handOver(given: Handover): boolean {
  if (given.path !== undefined && !within(workspace() ?? "", given.path)) return false;
  if (!useWorkbench.getState().toolWindows.some((window) => window.builtin === "aiAgent")) return false;
  useHandover.setState(({ waiting }) => ({ waiting: [...waiting, given] }));
  openToolWindow((window) => window.builtin === "aiAgent");
  return true;
}

/** All that waits, once. */
export function takeHandover(): Handover[] {
  const { waiting } = useHandover.getState();
  if (waiting.length) useHandover.setState({ waiting: [] });
  return waiting;
}
