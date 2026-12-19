// The refactoring preview of this window: a change set (from a language's refactoring or quick
// fix) shown before it is applied, the changes the user leaves out, and taking the last one back.

import { toast } from "@devforge/ui";
import { create } from "zustand";

import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";
import i18n from "../i18n.ts";
import type { Preview, TextChange } from "./changes.ts";

/** A file's part of a change set, as a refactoring gives it. */
export type FileChange =
  | { id?: string; path: string; kind: "edit"; edits: (Omit<TextChange, "id"> & { id?: string; old?: string; category?: string })[] }
  | { id?: string; path: string; kind: "create"; text: string }
  | { id?: string; path: string; kind: "move"; to: string }
  | { id?: string; path: string; kind: "delete" };

/** What a refactoring changes, its title and conflicts as message keys of `plugin` (the app's
 * own when none). */
export interface ChangeSet {
  title?: string;
  titleParams?: Record<string, unknown>;
  changes: FileChange[];
  conflicts?: unknown[];
}

interface Shown {
  changeSet: ChangeSet;
  preview: Preview;
  plugin: string | null;
}

interface RefactorState {
  shown: Shown | null;
  excluded: Set<string>;
  applying: boolean;
}

export const useRefactor = create<RefactorState>()(() => ({ shown: null, excluded: new Set(), applying: false }));

async function call<T>(method: string, params: unknown = null): Promise<T> {
  const client = await core();
  if (!client) throw new Error("no core");
  return client.request<T>(method, params);
}

/** The change set with every change and edit named as the core names them: `c<n>`, `c<n>e<m>`. */
export function named(set: ChangeSet): ChangeSet {
  return {
    ...set,
    changes: set.changes.map((change, n) => {
      const id = change.id || `c${n}`;
      if (change.kind !== "edit") return { ...change, id };
      return { ...change, id, edits: change.edits.map((edit, m) => ({ ...edit, id: edit.id || `${id}e${m}` })) };
    }),
  };
}

/** The edits of each file change, by its id. */
export function editsOf(set: ChangeSet): Map<string, TextChange[]> {
  const found = new Map<string, TextChange[]>();
  for (const change of set.changes) {
    if (change.kind === "edit" && change.id) {
      found.set(
        change.id,
        change.edits.map((edit) => ({ id: edit.id ?? "", start: edit.start, end: edit.end, text: edit.text })),
      );
    }
  }
  return found;
}

/** Shows `set` for the user to look over and apply. */
export async function previewRefactoring(set: ChangeSet, plugin: string | null = null): Promise<void> {
  const changeSet = named(set);
  try {
    const preview = await call<Preview>("refactor/preview", { changeSet });
    useRefactor.setState({ shown: { changeSet, preview, plugin }, excluded: new Set(), applying: false });
  } catch (reason) {
    toast({ title: errorText(reason), tone: "danger" });
  }
}

export function closeRefactoring(): void {
  if (!useRefactor.getState().applying) useRefactor.setState({ shown: null, excluded: new Set() });
}

export function setExcluded(excluded: Set<string>): void {
  useRefactor.setState({ excluded });
}

/** Takes the last applied refactoring back. */
export async function undoRefactoring(): Promise<void> {
  try {
    const { files } = await call<{ files: number }>("refactor/undo");
    toast({ title: i18n.t("refactor.undone", { count: files }), tone: "success" });
  } catch (reason) {
    toast({ title: errorText(reason), tone: "danger" });
  }
}

/** Applies what the user kept of the change set shown. */
export async function applyRefactoring(): Promise<void> {
  const { shown, excluded } = useRefactor.getState();
  if (!shown) return;
  useRefactor.setState({ applying: true });
  try {
    const { files } = await call<{ files: number }>("refactor/apply", { changeSet: shown.changeSet, exclude: [...excluded] });
    useRefactor.setState({ shown: null, excluded: new Set(), applying: false });
    toast({
      title: i18n.t("refactor.applied", { count: files }),
      tone: "success",
      action: { label: i18n.t("refactor.undo"), onClick: () => void undoRefactoring() },
    });
  } catch (reason) {
    useRefactor.setState({ applying: false });
    toast({ title: errorText(reason), tone: "danger" });
  }
}
