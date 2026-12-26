// The keys of other editors' that plugins bring (`editorKeys/list`): their module is loaded once
// and given to every text editor, and again when the plugin or its settings change.

import type { AttachKeys } from "@devforge/editor";
import { loadModule } from "@devforge/plugin-ui";
import { toast } from "@devforge/ui";

import { core, follow } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { loadNamespaces } from "../i18n.ts";
import { pluginFileUrl, sdkFor } from "../workbench/PluginModule.tsx";

interface Info {
  plugin: string;
  id: string;
  module: string;
  version: string;
  settings: Record<string, unknown>;
}

export interface Keys {
  attach: AttachKeys;
  settings: Record<string, unknown>;
}

const listeners = new Set<(keys: Keys | null) => void>();
let current: Keys | null = null;
/** What `current` was made of, to leave editors alone when nothing changed. */
let made = "null";
let started = false;
let asked = 0;

async function load(): Promise<void> {
  const turn = (asked += 1);
  try {
    const client = await core();
    const [info] = (await client?.request<Info[]>("editorKeys/list")) ?? [];
    if (turn !== asked) return;
    const wanted = JSON.stringify(info ?? null);
    if (wanted === made) return;
    // Its words are needed as soon as it shows a mode.
    if (client && info) await loadNamespaces(client, [info.plugin]);
    // A module's `define` gives a function here too: not a component but what takes an editor.
    const attach = info
      ? ((await loadModule(pluginFileUrl(info.plugin, info.module, info.version), sdkFor(info.plugin))) as unknown as AttachKeys)
      : null;
    if (turn !== asked) return;
    made = wanted;
    current = info && attach ? { attach, settings: info.settings } : null;
    for (const listener of listeners) listener(current);
  } catch (reason) {
    toast({ title: errorText(reason), tone: "danger" });
  }
}

/** Calls `listener` with the keys editors have, now if there are any, and when that changes. */
export function followKeys(listener: (keys: Keys | null) => void): () => void {
  listeners.add(listener);
  if (current) listener(current);
  if (!started) {
    started = true;
    follow("editorKeys/changed", () => void load());
    follow("settings/changed", () => void load());
    void load();
  }
  return () => void listeners.delete(listener);
}
