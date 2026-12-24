// Files to try something in that belong to no project.

import { toast } from "@devforge/ui";
import { create } from "zustand";

import { core } from "../dfp.ts";
import { openFile } from "../editor/store.ts";
import { errorText } from "../errors.ts";

export interface Scratch {
  path: string;
  name: string;
  preview: string;
  modifiedAt: number;
}

export const useScratches = create<{ open: "new" | "list" | null; files: Scratch[] }>()(() => ({ open: null, files: [] }));

export const closeScratches = () => useScratches.setState({ open: null });

const complain = (reason: unknown) => void toast({ title: errorText(reason), tone: "danger" });

export const newScratch = () => useScratches.setState({ open: "new" });

async function read(): Promise<Scratch[]> {
  const client = await core();
  return (await client?.request<Scratch[]>("scratches/list", null)) ?? [];
}

export async function showScratches(): Promise<void> {
  try {
    useScratches.setState({ files: await read(), open: "list" });
  } catch (reason) {
    complain(reason);
  }
}

export async function createScratch(extension: string): Promise<void> {
  closeScratches();
  try {
    const client = await core();
    const made = await client?.request<{ path: string }>("scratches/create", { extension });
    if (made) await openFile(made.path);
  } catch (reason) {
    complain(reason);
  }
}

export async function deleteScratch(path: string): Promise<void> {
  try {
    const client = await core();
    await client?.request("scratches/delete", { path });
    useScratches.setState({ files: await read() });
  } catch (reason) {
    complain(reason);
  }
}
