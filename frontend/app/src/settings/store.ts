// Settings on the page: the values windows apply (theme, editor), and the dialog's state.

import type { EditorOptionsValues } from "@devforge/editor";
import { DEFAULT_OPTIONS } from "@devforge/editor";
import { create } from "zustand";

import { core } from "../dfp.ts";
import { pattern } from "../todo/notes.ts";

/** Settings this page applies itself. */
const WATCHED = [
  "ai.notify",
  "ai.prices",
  "appearance.icons",
  "appearance.theme",
  "appearance.toolWindowButtons",
  "editor.fontSize",
  "editor.tabSize",
  "editor.insertSpaces",
  "editor.wordWrap",
  "editor.lineNumbers",
  "editor.inlayHints",
  "editor.stickyLines",
  "editor.colors",
  "editor.overview",
  "editor.minimap",
  "editor.indentGuides",
  "editor.bracketColors",
  "editor.inlineNotes",
  "editor.todoWords",
  "editor.autoSave",
  "editor.fileTypes",
  "editor.previews",
  "editor.selectOpened",
  "ai.agent",
  "ai.agentHistory",
  "ai.claudeProgram",
  "ai.codexProgram",
  "ai.opencodeProgram",
  "ai.externalAgents",
  "marketplace.notSuggested",
] as const;

interface SettingsStore {
  values: Record<string, unknown>;
  /** Whether the settings dialog is open. */
  open: boolean;
  /** The page to show when it opens; the first page if none. */
  page: string | null;
  /** What to show of a page that a plugin draws, such as the kind of SDK to choose. */
  part: string | null;
}

export const useSettings = create<SettingsStore>()(() => ({ values: {}, open: false, page: null, part: null }));

export const openSettings = (page: string | null = null, part: string | null = null) => useSettings.setState({ open: true, page, part });
/** Opens the settings at the page of `plugin`. */
export async function openPluginSettings(plugin: string): Promise<void> {
  const pages = await (await core())?.request<{ id: string; plugin: string }[]>("settings/pages").catch(() => []);
  openSettings(pages?.find((page) => page.plugin === plugin)?.id ?? null);
}
/** Saves the user's value of a setting. */
export async function saveSetting(key: string, value: unknown): Promise<void> {
  const client = await core();
  await client?.request("settings/set", { key, value });
}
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
    inlayHints: pick("inlayHints", DEFAULT_OPTIONS.inlayHints, isBoolean),
    stickyLines: pick("stickyLines", DEFAULT_OPTIONS.stickyLines, isBoolean),
    colors: pick("colors", DEFAULT_OPTIONS.colors, isBoolean),
    overview: pick("overview", DEFAULT_OPTIONS.overview, isBoolean),
    minimap: pick("minimap", DEFAULT_OPTIONS.minimap, isBoolean),
    indentGuides: pick("indentGuides", DEFAULT_OPTIONS.indentGuides, isBoolean),
    bracketColors: pick("bracketColors", DEFAULT_OPTIONS.bracketColors, isBoolean),
    todoPattern: "editor.todoWords" in values ? (pattern(values["editor.todoWords"]) ?? "") : DEFAULT_OPTIONS.todoPattern,
  };
}

const systemDark = typeof matchMedia === "function" ? matchMedia("(prefers-color-scheme: dark)") : null;

/** A contributed theme's colors (`themes/get`). */
interface ThemeColors {
  base: "light" | "dark";
  colors: Record<string, string>;
}

/** The design variables a contributed theme set, to take back when it changes. */
let applied: string[] = [];
/** Applying themes one at a time, the last request winning. */
let applying = 0;

/** The colors of a contributed theme, or null for a platform theme or one that is gone. */
async function contributed(theme: unknown): Promise<ThemeColors | null> {
  if (typeof theme !== "string" || ["system", "light", "dark"].includes(theme)) return null;
  const client = await core();
  if (!client) return null;
  try {
    return await client.request<ThemeColors>("themes/get", { id: theme });
  } catch {
    // Its plugin is off or gone: the system's theme, as the core does for new windows.
    return null;
  }
}

/**
 * Colors the page by the theme setting: `system` follows the operating system, `light` and
 * `dark` are the platform's, anything else a plugin's theme over its base.
 */
async function applyTheme(): Promise<void> {
  const request = ++applying;
  const theme = useSettings.getState().values["appearance.theme"];
  const custom = await contributed(theme);
  if (request !== applying) return;
  const dark = custom ? custom.base === "dark" : theme === "dark" || (theme !== "light" && (systemDark?.matches ?? false));
  // Colors change at once rather than fading through every transition on the page.
  const root = document.documentElement;
  root.classList.add("df-theme-switching");
  for (const name of applied) root.style.removeProperty(name);
  applied = Object.keys(custom?.colors ?? {}).map((token) => `--df-${token}`);
  for (const [token, color] of Object.entries(custom?.colors ?? {})) root.style.setProperty(`--df-${token}`, color);
  root.classList.toggle("dark", dark);
  requestAnimationFrame(() => root.classList.remove("df-theme-switching"));
}

/** Takes over the colors the boot script set for the first frame, so a change removes them. */
function adoptBootColors(): void {
  applied = Object.keys(window.__DEVFORGE_BOOT__?.colors ?? {}).map((token) => `--df-${token}`);
}

async function load(keys: readonly string[]): Promise<void> {
  const client = await core();
  if (!client) return;
  try {
    const values = await client.request<Record<string, unknown>>("settings/get", { keys });
    useSettings.setState((state) => ({ values: { ...state.values, ...values } }));
    if (keys.includes("appearance.theme")) void applyTheme();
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
  adoptBootColors();
  systemDark?.addEventListener("change", () => void applyTheme());
  // A theme's plugin turned on or off.
  client.subscribe("themes/changed", () => void applyTheme());
  await load(WATCHED);
}
