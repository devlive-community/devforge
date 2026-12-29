// The text of documents, which the core asks a window for (`fileTexts/wanted`): a plugin's module
// reads it (crates/app/devforge-desktop/src/file_texts.rs).

import { loadModule, type ReadText } from "@devforge/plugin-ui";

import { core, follow } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { loadNamespaces } from "../i18n.ts";
import { pluginFileUrl, sdkFor } from "../workbench/PluginModule.tsx";
import { binaryFile } from "./binaryFile.ts";
import { editorFor } from "./fileEditorFor.ts";
import { useFileEditors } from "./fileEditors.ts";

interface Source {
  path: string;
  size: number;
  plugin: string;
  version: string;
  module: string;
}

interface Wanted extends Source {
  id: number;
}

const readers = new Map<string, Promise<ReadText>>();

async function read({ path, size, plugin, version, module }: Source): Promise<string> {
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

/** What gives the text of the file at `path`, if a plugin does; it rejects with an error to show. */
export function readerOf(path: string): (() => Promise<string>) | null {
  const editor = editorFor(useFileEditors.getState().editors, path, true);
  if (!editor?.textModule) return null;
  const { plugin, version, textModule: module } = editor;
  return async () => {
    const client = await core();
    const { size } = (await client?.request<{ size: number }>("files/bytes", { path, from: 0, length: 0 })) ?? { size: 0 };
    return read({ path, size, plugin, version, module });
  };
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
