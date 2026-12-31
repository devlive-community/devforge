// Saving without being asked: when the user leaves an editor or the window, and after a pause.
// The core decides what can be saved so without losing anything.

import { toast } from "@devforge/ui";

import { core } from "../dfp.ts";
import i18n from "../i18n.ts";
import { connectionLost } from "../remote/ConnectionLost.tsx";
import { useSettings } from "../settings/store.ts";
import { whileSaving } from "./saving.ts";

/** How long nothing is typed before the documents are saved. */
const PAUSE_MS = 1_500;

type Mode = "off" | "leave" | "pause";

function mode(): Mode {
  const value = useSettings.getState().values["editor.autoSave"];
  return value === "leave" || value === "pause" ? value : "off";
}

/** Files the user was told about, until they are saved. */
const told = new Set<string>();

/** A document the user left, with its version then, asked for once what was typed is sent. */
export interface Left {
  id: number;
  version?: () => number;
}

async function save(left?: readonly Left[], still = false, all = !left): Promise<void> {
  const client = await core();
  if (!client) return;
  try {
    const versions = left?.flatMap(({ id, version }) => (version ? [[id, version()]] : []));
    const params = { ...(left ? { ids: left.map(({ id }) => id), versions } : {}), typing: still };
    const { changedOnDisk } = await client.request<{ changedOnDisk: string[] }>("documents/saveUnasked", params);
    const now = new Set(changedOnDisk);
    for (const path of told) if (!now.has(path) && all) told.delete(path);
    for (const path of changedOnDisk) {
      if (told.has(path)) continue;
      told.add(path);
      toast({
        title: i18n.t("editor.notAutoSaved", { name: path.split(/[\\/]/).at(-1) ?? path }),
        description: i18n.t("editor.notAutoSavedHint"),
      });
    }
  } catch (reason) {
    // The tab still shows the changes as unsaved, and saving by hand tells why it fails.
    console.warn("documents/saveUnasked", reason);
  }
}

/**
 * Saves documents the user turned away from, if that is wanted; all of the window's without
 * `left`. One typed in again by the time the core hears of it is left alone. `typing` settles when what was typed has reached the core. `still`: the user only
 * paused, so the core leaves alone what is under the cursor. `all`: `left` are all there are.
 */
export async function saveLeft(typing: () => Promise<unknown>, left?: readonly Left[], still = false, all = !left): Promise<void> {
  if (mode() === "off" || connectionLost()) return;
  await whileSaving(typing().then(() => save(left, still, all)));
}

const inEditor = (target: EventTarget | null) => target instanceof Element && target.closest(".cm-editor, [data-file-pane]") !== null;

let pause: ReturnType<typeof setTimeout> | undefined;

/** A document of this window was changed. */
export function changed(typing: () => Promise<unknown>): void {
  if (mode() !== "pause") return;
  clearTimeout(pause);
  pause = setTimeout(() => void saveLeft(typing, undefined, true), PAUSE_MS);
}

/** Saves what is `opened` when the focus leaves the editors for another part of the window, or the window. */
export function watchLeaving(typing: () => Promise<unknown>, opened: () => readonly Left[]): void {
  const leave = () => void saveLeft(typing, opened(), false, true);
  let editing = false;
  document.addEventListener("focusin", (event) => {
    const now = inEditor(event.target);
    if (editing && !now) leave();
    editing = now;
  });
  window.addEventListener("blur", leave);
}
