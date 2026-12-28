// Comparing a file, or what is selected in it, with another file or with the clipboard.

import { toast } from "@devforge/ui";
import i18next from "i18next";
import { create } from "zustand";

import { showDiff, type DiffPicture, type DiffSide } from "../diff/store.ts";
import { core } from "../dfp.ts";
import { sendTyping } from "../editor/store.ts";
import { errorText } from "../errors.ts";
import { isPicture } from "../preview/kinds.ts";
import { useFolders } from "./folders.ts";

export interface Candidate {
  path: string;
  name: string;
  folder: string;
}

/** What is compared: a file, or the part of it that was selected. */
interface Base extends DiffSide {
  path: string;
  name: string;
}

interface CompareStore {
  base: Base | null;
  /** What it is compared with: a file to pick, or a text to paste. */
  asking: "file" | "text" | null;
  /** The files to pick from before anything is typed. */
  recent: Candidate[];
}

export const useCompare = create<CompareStore>()(() => ({ base: null, asking: null, recent: [] }));

export const closeCompare = () => useCompare.setState({ base: null, asking: null });

const complain = (reason: unknown) => void toast({ title: errorText(reason), tone: "danger" });
const nameOf = (path: string) => path.split(/[\\/]/).pop() ?? path;

async function textOf(path: string): Promise<string> {
  const client = await core();
  return client ? (await client.request<{ text: string }>("document/text", { path })).text : "";
}

async function baseOf(path: string, selected: string | undefined): Promise<Base> {
  const name = nameOf(path);
  if (selected) return { path, name, title: i18next.t("compare.selection", { name }), text: selected };
  await sendTyping();
  return { path, name, title: path, text: await textOf(path) };
}

const pictureOf = async (path: string) => (await core())?.request<DiffPicture>("files/image", { path });

/** Asks for the file to compare `path`, or `selected` in it, with. */
export async function compareWithFile(path: string, selected?: string): Promise<void> {
  try {
    const client = await core();
    const [base, recent] = await Promise.all([isPicture(path) ? { path, name: nameOf(path), title: path, text: "" } : baseOf(path, selected), client?.request<Candidate[]>("recentFiles/list", null).catch(() => [])]);
    useCompare.setState({ base, asking: "file", recent: (recent ?? []).filter((file) => file.path !== path && isPicture(file.path) === isPicture(path)) });
  } catch (reason) {
    complain(reason);
  }
}

/** Compares `path`, or `selected` in it, with the clipboard, or a text pasted when it cannot be read. */
export async function compareWithClipboard(path: string, selected?: string): Promise<void> {
  try {
    const base = await baseOf(path, selected);
    const text = await navigator.clipboard.readText().catch(() => null);
    if (text === null) useCompare.setState({ base, asking: "text" });
    else show(base, { title: i18next.t("compare.clipboard"), text });
  } catch (reason) {
    complain(reason);
  }
}

function show(base: Base, other: DiffSide): void {
  closeCompare();
  showDiff({ title: i18next.t("compare.title", { name: base.name }), left: other, right: { title: base.title, text: base.text } });
}

/** Asks for the folder to compare `folder` with, and compares them. */
export async function compareWithFolder(folder: string): Promise<void> {
  try {
    const client = await core();
    const picked = await client?.request<{ path: string | null }>("shell/pickFolder", null);
    if (picked?.path) useFolders.setState({ left: folder, right: picked.path });
  } catch (reason) {
    complain(reason);
  }
}

export async function compareTo(path: string): Promise<void> {
  const { base } = useCompare.getState();
  if (!base) return;
  try {
    if (isPicture(base.path) && isPicture(path)) {
      const [other, own] = await Promise.all([pictureOf(path), pictureOf(base.path)]);
      closeCompare();
      return showDiff({ title: i18next.t("compare.title", { name: base.name }), left: { title: path, picture: other }, right: { title: base.title, picture: own } });
    }
    show(base, { title: path, text: await textOf(path) });
  } catch (reason) {
    complain(reason);
  }
}

export function compareToText(text: string): void {
  const { base } = useCompare.getState();
  if (base) show(base, { title: i18next.t("compare.clipboard"), text });
}

/** Asks for a file outside the project with the system's dialog. */
export async function compareToPicked(): Promise<void> {
  const client = await core();
  const picked = await client?.request<{ path: string | null }>("shell/pickFile", null).catch(complain);
  if (picked?.path) await compareTo(picked.path);
}
