// Carries out the window's key bindings (`keymap/bindings`), following keymap and menu changes.
// On macOS the menu bar runs the bindings it shows; the page runs the rest, chords included.

import { toast } from "@devforge/ui";

import { core } from "../dfp.ts";
import { runAction } from "../editor/saving.ts";
import { errorText } from "../errors.ts";
import { KeyDispatcher, keystroke, type Binding } from "./keys.ts";

/** Whether keys pressed in `target` type into it. */
function isField(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return target.isContentEditable || target.closest("input, textarea, select, [contenteditable='true']") !== null;
}

/** Starts carrying out key bindings in this window. */
export async function connectKeymap(): Promise<void> {
  const client = await core();
  if (!client) return;
  const keys = new KeyDispatcher();
  const load = async () => {
    try {
      keys.setBindings(await client.request<Binding[]>("keymap/bindings"));
    } catch (reason) {
      console.warn("loading key bindings failed", reason);
    }
  };
  // Keymap edits, plugins coming and going and the window's state all show as menu changes.
  client.subscribe("menus/changed", () => void load());
  await load();

  window.addEventListener("blur", () => keys.reset());
  // Bubbling, so a focused component that handles a key itself (the editor) keeps it.
  window.addEventListener("keydown", (event) => {
    if (event.defaultPrevented || event.isComposing || event.repeat) return;
    // A dialog owns the keyboard while it is open.
    if (document.querySelector("[aria-modal='true']")) return;
    const stroke = keystroke(event);
    if (!stroke) return;
    const outcome = keys.feed(stroke, event.timeStamp, isField(event.target));
    if (outcome.kind === "none") return;
    event.preventDefault();
    if (outcome.kind !== "run") return;
    runAction(outcome.action, () => client.request("actions/run", { id: outcome.action })).catch((reason: unknown) => {
      toast({ title: errorText(reason), tone: "danger" });
    });
  });
}
