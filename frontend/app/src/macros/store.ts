// Recording and playing macros. The core keeps them for the user (macros.rs): the last one
// recorded, and those given a name.

import { macroRecording, startMacro, stopMacro, type MacroStep } from "@devforge/editor";
import { toast } from "@devforge/ui";
import i18next from "i18next";
import { create } from "zustand";

import { core } from "../dfp.ts";
import { activeCommands } from "../editor/store.ts";
import { errorText } from "../errors.ts";

export interface Macro {
  id: number;
  /** Empty for the last one recorded. */
  name: string;
  steps: MacroStep[];
}

interface MacrosStore {
  recording: boolean;
  /** The macros listed, while the dialog is open. */
  listed: Macro[] | null;
}

export const useMacros = create<MacrosStore>()(() => ({ recording: false, listed: null }));

const complain = (reason: unknown) => void toast({ title: errorText(reason), tone: "danger" });

async function call<T>(method: string, params: unknown = null): Promise<T | undefined> {
  const client = await core();
  return client?.request<T>(method, params);
}

const list = async () => (await call<Macro[]>("macros/list")) ?? [];

/** Starts recording, or ends it and keeps what was recorded. */
export async function toggleRecording(): Promise<void> {
  if (!macroRecording()) {
    if (!activeCommands()) {
      toast({ title: i18next.t("editor.noEditor") });
      return;
    }
    startMacro();
    useMacros.setState({ recording: true });
    activeCommands()?.focus();
    return;
  }
  const steps = stopMacro() ?? [];
  useMacros.setState({ recording: false });
  activeCommands()?.focus();
  if (steps.length === 0) {
    toast({ title: i18next.t("macros.nothing"), tone: "warning" });
    return;
  }
  try {
    await call("macros/record", { steps });
    toast({ title: i18next.t("macros.recorded"), description: i18next.t("macros.recordedHint"), tone: "success" });
  } catch (reason) {
    complain(reason);
  }
}

/** Whether `steps` paste before they copy something themselves. */
function pastesFirst(steps: readonly MacroStep[]): boolean {
  return steps.find((step) => step.kind === "copy" || step.kind === "cut" || step.kind === "paste")?.kind === "paste";
}

export async function play(steps: readonly MacroStep[], times: number): Promise<void> {
  const editor = activeCommands();
  if (!editor) {
    toast({ title: i18next.t("editor.noEditor") });
    return;
  }
  const clipboard = pastesFirst(steps) ? await navigator.clipboard.readText().catch(() => null) : null;
  if (!editor.playMacro(steps, times, clipboard)) toast({ title: i18next.t("macros.cannotPlay"), tone: "warning" });
}

/** Plays the last macro recorded. */
export async function playLast(): Promise<void> {
  try {
    const last = (await list()).find((macro) => macro.name === "");
    if (last) await play(last.steps, 1);
    else toast({ title: i18next.t("macros.none") });
  } catch (reason) {
    complain(reason);
  }
}

/** Opens the list, complete from its first frame. */
export async function showMacros(): Promise<void> {
  try {
    useMacros.setState({ listed: await list() });
  } catch (reason) {
    complain(reason);
  }
}

async function change(method: string, params: unknown): Promise<boolean> {
  try {
    await call(method, params);
    useMacros.setState({ listed: await list() });
    return true;
  } catch (reason) {
    complain(reason);
    return false;
  }
}

export const saveMacro = (name: string, steps: readonly MacroStep[]) => change("macros/save", { name, steps });
export const deleteMacro = (id: number) => change("macros/delete", { id });
