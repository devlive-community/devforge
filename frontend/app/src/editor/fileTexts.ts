// The text of documents, which the core asks a window for (`fileTexts/wanted`): a plugin's module
// reads it (crates/app/devforge-desktop/src/file_texts.rs).

import { loadModule, type ReadText } from "@devforge/plugin-ui";

import { core, follow } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { loadNamespaces } from "../i18n.ts";
import { pluginFileUrl, sdkFor } from "../workbench/PluginModule.tsx";
import { binaryFile } from "./binaryFile.ts";

interface Wanted {
  id: number;
  path: string;
  size: number;
  plugin: string;
  version: string;
  module: string;
}

const readers = new Map<string, Promise<ReadText>>();

async function read({ path, size, plugin, version, module }: Wanted): Promise<string> {
  const code = `${plugin} ${version} ${module}`;
  let reader = readers.get(code);
  if (!reader) {
    // A module's `define` gives a function here: not a component but what reads a text.
    reader = loadModule(pluginFileUrl(plugin, module, version), sdkFor(plugin)) as unknown as Promise<ReadText>;
    readers.set(code, reader);
    reader.catch(() => readers.delete(code));
  }
  return (await reader)(binaryFile(path, path.split(/[\\/]/).pop() ?? path, size));
}

async function answer(wanted: Wanted): Promise<void> {
  const client = await core();
  if (!client || !(await client.request<boolean>("fileTexts/claim", { id: wanted.id }))) return;
  let given: { text: string } | { reason: string };
  try {
    await loadNamespaces(client, [wanted.plugin]);
    given = { text: await read(wanted) };
  } catch (reason) {
    given = { reason: reason instanceof Error && !("code" in reason) ? reason.message : errorText(reason) };
  }
  await client.request("fileTexts/answer", { id: wanted.id, ...given });
}

export function connectFileTexts(): void {
  follow("fileTexts/wanted", (params) => void answer(params as Wanted).catch((reason: unknown) => console.warn("fileTexts", reason)));
}
