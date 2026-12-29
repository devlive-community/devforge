// What other parts of the IDE hand to the Agent's composer, which takes it once it is shown.

import { toast } from "@devforge/ui";
import { create } from "zustand";

import { readerOf } from "../editor/fileTexts.ts";
import { errorText } from "../errors.ts";
import { useWorkbench } from "../workbench/store.ts";
import { openToolWindow } from "../workbench/openToolWindow.ts";
import { within } from "./fileNames.ts";
import { workspace } from "./host.ts";
import { MOST_BYTES } from "./texts.ts";

export interface Handover {
  /** Attached to the next message: pictures, and texts of up to 256 KiB. */
  files?: File[];
  /** A file of the project, which the message mentions, or a document from elsewhere, whose text goes along. */
  path?: string;
}

export const useHandover = create<{ waiting: Handover[] }>()(() => ({ waiting: [] }));

/** `text` of the document at `path` to attach, as much of it as fits. */
function asFile(path: string, text: string): File {
  const name = `${path.split(/[\\/]/).pop() ?? path}.txt`;
  const bytes = new TextEncoder().encode(text);
  if (bytes.length <= MOST_BYTES) return new File([bytes], name, { type: "text/plain" });
  // For the model, so in one language. A letter cut in two at the end is left out.
  const note = "\n(the rest of the document is left out)\n";
  const start = new TextDecoder().decode(bytes.subarray(0, MOST_BYTES - note.length - 4), { stream: true });
  return new File([start, note], name, { type: "text/plain" });
}

/** Hands `given` over and shows the Agent; false, with nothing done, where that cannot be. */
export function handOver(given: Handover): boolean {
  const { path } = given;
  const outside = path !== undefined && !within(workspace() ?? "", path);
  const read = outside ? readerOf(path) : null;
  if (outside && !read) return false;
  if (!useWorkbench.getState().toolWindows.some((window) => window.builtin === "aiAgent")) return false;
  const wait = (one: Handover) => useHandover.setState(({ waiting }) => ({ waiting: [...waiting, one] }));
  if (read && path !== undefined) {
    if (given.files) wait({ files: given.files });
    void read().then(
      (text) => wait({ files: [asFile(path, text)] }),
      (reason: unknown) => toast({ title: reason instanceof Error ? reason.message : errorText(reason), tone: "danger" }),
    );
  } else wait(given);
  openToolWindow((window) => window.builtin === "aiAgent");
  return true;
}

/** All that waits, once. */
export function takeHandover(): Handover[] {
  const { waiting } = useHandover.getState();
  if (waiting.length) useHandover.setState({ waiting: [] });
  return waiting;
}
