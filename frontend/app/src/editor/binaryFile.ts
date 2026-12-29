// A file that is not text, as plugins read it: its bytes in parts.

import type { ArchiveEntry, BinaryFile } from "@devforge/plugin-ui";

import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";

export function binaryFile(path: string, name: string, size: number): BinaryFile {
  return {
    path,
    name,
    size,
    async bytes(from, length) {
      try {
        const client = await core();
        const { data } = (await client?.request<{ data: string }>("files/bytes", { path, from, length })) ?? { data: "" };
        return Uint8Array.from(atob(data), (char) => char.charCodeAt(0));
      } catch (reason) {
        throw new Error(errorText(reason));
      }
    },
    async entries() {
      try {
        const client = await core();
        return (await client?.request<{ root: string; entries: ArchiveEntry[] }>("files/entries", { path })) ?? { root: "", entries: [] };
      } catch (reason) {
        throw new Error(errorText(reason));
      }
    },
  };
}
