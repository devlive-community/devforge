// The project's files in conversations: names that open them, and files dropped on a composer.

import { toast } from "@devforge/ui";
import i18next from "i18next";
import { useEffect, useState, type DragEvent } from "react";

import { openFile } from "../editor/store.ts";
import { errorText } from "../errors.ts";
import { inserted, mentionOf, within, type Place } from "./fileNames.ts";
import { call, workspace } from "./host.ts";

/** What a dragged file or folder of the IDE carries: its whole path. */
const PATH_TYPE = "application/x-devforge-path";

/** Files found by the name they were written with. One not found may be there later. */
const known = new Map<string, string>();

export const pathOf = (name: string): string | undefined => known.get(name);

/** Looks up `names`; whether one was found that was not known before. */
export async function lookUp(names: readonly string[]): Promise<boolean> {
  const unknown = [...new Set(names)].filter((name) => !known.has(name));
  if (!unknown.length || !workspace()) return false;
  const found = await call<Record<string, string>>("search/named", { names: unknown }).catch(() => ({}));
  for (const [name, path] of Object.entries(found)) known.set(name, path);
  return Object.keys(found).length > 0;
}

/** Shows the file `place` names in the editor, at its line. */
export async function openPlace(place: Place): Promise<void> {
  await lookUp([place.name]);
  const path = known.get(place.name);
  if (!path) {
    toast({ title: i18next.t("ai.files.notFound", { name: place.name }), tone: "warning" });
    return;
  }
  try {
    await openFile(path, place.line ? { reveal: { line: place.line - 1, from: 0, to: 0 } } : {});
  } catch (reason) {
    // Gone since: it is looked up anew.
    known.delete(place.name);
    toast({ title: errorText(reason), tone: "danger" });
  }
}

/** Looks up `names` and draws again once some are found. */
export function useFiles(names: readonly string[]): void {
  const [, drawn] = useState(0);
  const all = names.join("\n");
  useEffect(() => {
    let live = true;
    if (all) void lookUp(all.split("\n")).then((some) => some && live && drawn((n) => n + 1));
    return () => {
      live = false;
    };
  }, [all]);
}

export interface DropTarget {
  onDragOver(event: DragEvent<HTMLElement>): void;
  onDrop(event: DragEvent<HTMLElement>): void;
}

/**
 * Takes files dropped on a composer into its text: as mentions, or as paths for an agent that
 * knows no mentions. `onFiles` takes files dropped from outside the IDE, which have no path.
 */
export function fileDrop(set: (change: (text: string) => string) => void, how: { mentions: boolean; onFiles?: (files: File[]) => void }): DropTarget {
  const taken = (data: DataTransfer) => data.types.includes(PATH_TYPE) || (how.onFiles !== undefined && data.types.includes("Files"));
  return {
    onDragOver(event) {
      if (!taken(event.dataTransfer)) return;
      event.preventDefault();
      event.dataTransfer.dropEffect = "copy";
    },
    onDrop(event) {
      if (!taken(event.dataTransfer)) return;
      event.preventDefault();
      const path = event.dataTransfer.getData(PATH_TYPE);
      if (!path) return how.onFiles?.([...event.dataTransfer.files]);
      const field = event.currentTarget.querySelector("textarea");
      void (async () => {
        const inside = within(workspace() ?? "", path);
        let piece = inside || path;
        if (how.mentions && inside) {
          await lookUp([inside]);
          piece = mentionOf(known.has(inside) ? "file" : "folder", inside);
        }
        let cursor = 0;
        set((text) => {
          const made = inserted(text, piece, field?.selectionStart ?? text.length, field?.selectionEnd ?? text.length);
          cursor = made.at;
          return made.text;
        });
        requestAnimationFrame(() => {
          field?.focus();
          field?.setSelectionRange(cursor, cursor);
        });
      })();
    },
  };
}
