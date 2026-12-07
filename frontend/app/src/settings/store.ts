// Settings on the page: the values windows apply (theme, editor), and the dialog's state.

import type { EditorOptionsValues } from "@devforge/editor";
import { DEFAULT_OPTIONS } from "@devforge/editor";
import { create } from "zustand";

import { core } from "../dfp.ts";

/** Settings this page applies itself. */
const WATCHED = [
  "appearance.theme",
  "editor.fontSize",
  "editor.tabSize",
  "editor.insertSpaces",
  "editor.wordWrap",
  "editor.lineNumbers",
] as const;

interface SettingsStore {
  values: Record<string, unknown>;
  /** Whether the settings dialog is open. */
  open: boolean;
  /** The page to show when it opens; the first page if none. */
  page: string | null;
}

export const useSettings = create<SettingsStore>()(() => ({ values: {}, open: false, page: null }));

export const openSettings = (page: string | null = null) => useSettings.setState({ open: true, page });
export const closeSettings = () => useSettings.setState({ open: false });

/** The editor settings from `values`, defaults filling gaps. */
export function editorOptions(values: Record<string, unknown>): EditorOptionsValues {
  const pick = <T,>(key: string, fallback: T, check: (v: unknown) => v is T): T => {
    const value = values[`editor.${key}`];
    return check(value) ? value : fallback;
  };
  const isNumber = (v: unknown): v is number => typeof v === "number";
  const isBoolean = (v: unknown): v is boolean => typeof v === "boolean";
  return {
    fontSize: pick("fontSize", DEFAULT_OPTIONS.fontSize, isNumber),
    tabSize: pick("tabSize", DEFAULT_OPTIONS.tabSize, isNumber),
    insertSpaces: pick("insertSpaces", DEFAULT_OPTIONS.insertSpaces, isBoolean),
    wordWrap: pick("wordWrap", DEFAULT_OPTIONS.wordWrap, isBoolean),
    lineNumbers: pick("lineNumbers", DEFAULT_OPTIONS.lineNumbers, isBoolean),
  };
}

const systemDark = typeof matchMedia === "function" ? matchMedia("(prefers-color-scheme: dark)") : null;

/** Colors the page by the theme setting; `system` follows the operating system. */
function applyTheme(): void {
  const theme = useSettings.getState().values["appearance.theme"];
  const dark = theme === "dark" || (theme !== "light" && (systemDark?.matches ?? false));
  // Colors change at once rather than fading through every transition on the page.
  const root = document.documentElement;
  root.classList.add("df-theme-switching");
  root.classList.toggle("dark", dark);
  requestAnimationFrame(() => root.classList.remove("df-theme-switching"));
}

async function load(keys: readonly string[]): Promise<void> {
  const client = await core();
  if (!client) return;
  try {
    const values = await client.request<Record<string, unknown>>("settings/get", { keys });
    useSettings.setState((state) => ({ values: { ...state.values, ...values } }));
    if (keys.includes("appearance.theme")) applyTheme();
  } catch (reason) {
    console.warn("loading settings failed", reason);
  }
}

/** Loads the settings this page applies, follows their changes and opens the dialog on request. */
export async function connectSettings(): Promise<void> {
  const client = await core();
  if (!client) return;
  client.subscribe("settings/changed", (params) => {
    const keys = ((params as { keys?: unknown } | null)?.keys ?? []) as string[];
    const wanted = keys.filter((key) => (WATCHED as readonly string[]).includes(key));
    if (wanted.length > 0) void load(wanted);
  });
  client.subscribe("settings/open", () => openSettings());
  systemDark?.addEventListener("change", applyTheme);
  await load(WATCHED);
}
