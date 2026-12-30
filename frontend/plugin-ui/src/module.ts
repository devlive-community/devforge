// UI modules: plugin components the host mounts in its own React tree.
//
// A module is an ES module in the plugin's `ui/` folder. Its default export receives the SDK
// and returns the component to mount:
//
//   export default function define(sdk) {
//     const { React, ui } = sdk;
//     return function Panel() {
//       return React.createElement(ui.Empty, { title: sdk.t("panel.empty") });
//     };
//   }
//
// The SDK carries the host's React and components, so a module never bundles its own and
// always matches the host's theme. Modules style themselves with those components and the
// host's design variables (`var(--df-…)` in inline styles); the host's utility classes are
// generated from its own sources only and may be missing for a module. Modules run with the page's rights: only plugins granted
// the `ui-module` permission (reviewed and signed) may ship one.

import type { ComponentType } from "react";

/**
 * The plugin's own code behind its UI module (a process plugin's executable), started on the
 * first call. Calls carry the window the module runs in; failures reject with the plugin's
 * `{ code, params }` error.
 */
export interface BackendApi {
  /** Calls `method` of the plugin's code. */
  call<T = unknown>(method: string, params?: unknown): Promise<T>;
  /**
   * Calls `handler` with what the plugin's code emits under `topic` for this window (or for
   * every window). Returns the function that stops it.
   */
  on(topic: string, handler: (data: unknown) => void): () => void;
}

/**
 * One side of a comparison: a text, or a picture as its media type and base64, `null` where there
 * is none (hosts from 0.3.0).
 */
export type DiffSide = { title?: string; text: string } | { title?: string; picture: { type: string; data: string } | null };

/** What a module gets from the host. */
export interface PluginUiSdk {
  /** Version of this interface. */
  apiVersion: 1;
  plugin: string;
  /** The host's React. */
  React: typeof import("react");
  /**
   * The host's components. Among them `CodeField`, a small code editor for a text that is no
   * file (see `CodeFieldProps` in the app's workbench/CodeField.tsx): the module gives it the
   * colors, or a file name whose grammar has them (`language`), and the completions. `Markdown`
   * shows a `text` in Markdown, its own HTML as text; `ConsoleText` a `text` a program wrote, in
   * its colors and with the files it names linked.
   */
  ui: Record<string, unknown>;
  /** Translates a key of the plugin. */
  t(key: string, values?: Record<string, unknown>): string;
  /** Runs a command; the core decides whether the plugin may. */
  run(command: string, args?: unknown): Promise<unknown>;
  /** The plugin's own code. */
  backend: BackendApi;
  /**
   * Shows two texts side by side in a dialog with what changed between them marked: `left` as
   * it was, `right` as it is, both texts or both pictures. Throws `diff.invalid` when they are
   * neither.
   */
  showDiff(request: { title?: string; left: DiffSide; right: DiffSide }): void;
  /**
   * Opens the file at `path` in the editor, showing `at` (zero-based line, UTF-16 columns
   * `[from, to)`) when given.
   */
  openFile(path: string, at?: { line: number; from: number; to: number }): void;
  /**
   * Opens the tool window `id` (`<plugin>.<window>`), also one of another plugin; does nothing
   * when there is none.
   */
  openToolWindow(id: string): void;
  /**
   * Opens the settings at the plugin's own page `page`, the `id` of its `settingsPage`; `part` is
   * given to the page's module as `part`. Absent on hosts before 0.3.0.
   */
  openSettings?(page: string, part?: string): void;
  /** Opens the folder `path` as a project in its own window, or shows the window it has. */
  openProject(path: string): Promise<void>;
  /** Opens an `http` or `https` address in the user's browser. */
  openUrl(url: string): Promise<void>;
  /**
   * Changes files as one, with an undo: an open file in its editor, left unsaved; any other on
   * disk. `start` and `end` are bytes of the file's text, `old` what is there now; when it is
   * not, the user is shown what stands against the change. Resolves once done or shown.
   */
  applyChanges(set: {
    /** A message key of the plugin that says what the change is. */
    title?: string;
    titleParams?: Record<string, unknown>;
    changes: (
      | { path: string; kind: "edit"; edits: { start: number; end: number; old?: string; text: string }[] }
      /** A new file. */
      | { path: string; kind: "create"; text: string }
    )[];
  }): Promise<void>;
  /** Lets the user choose a file in the system's dialog; its full path, or null when they cancel. */
  pickFile(): Promise<string | null>;
  /** As `pickFile`, for a folder. */
  pickFolder(): Promise<string | null>;
  /**
   * The web addresses and files that `line`, one a program wrote, names: `[start, end)` in
   * UTF-16 units and what opens each. Files are found as the run console finds them, also from
   * `folder`, where the program ran. Empty when it names none.
   */
  linksIn(line: string, folder?: string): Promise<{ start: number; end: number; open(): void }[]>;
  /**
   * Lets the user say in the system's dialog where a file is saved, offering `name`; its full
   * path, or null when they cancel. The plugin's code writes the file.
   */
  saveFile(name: string): Promise<string | null>;
  /** As `saveFile`, and writes `text` there. Absent on hosts before 0.3.0. */
  saveText?(name: string, text: string): Promise<string | null>;
  /**
   * Saves every file with unsaved changes, what was typed just now included. For before
   * something reads or replaces the files on disk; rejects when one could not be saved.
   */
  saveFiles(): Promise<void>;
  /** The file of the editor the user works in (the active tab of the active group), or null. */
  activeFile(): string | null;
  /** Calls `listener` with the active editor's file each time it changes; returns a stop. */
  onActiveFile(listener: (path: string | null) => void): () => void;
  /**
   * AI the user set up, through the IDE's AI policy and request log. `commitMessage` writes a
   * commit message for a diff with the model of the commit role; it rejects with the IDE's AI
   * error codes (`ai.not-configured` when no model is chosen). `toAgent` shows the Agent with
   * `files` (pictures, and texts of up to 256 KiB) attached to the next message and the file at
   * `path` mentioned in it; the user sends it. Of a document outside the project the text is
   * attached, as its `textModule` gives it. It returns false, with nothing done, when there is
   * no Agent or no text of a file outside the project; hosts from 0.3.0. Absent on hosts without AI.
   */
  ai?: {
    commitMessage(diff: string, root?: string): Promise<string>;
    toAgent?(given: { files?: File[]; path?: string }): boolean;
  };
  /**
   * Takes `command`, one of the plugin's own (`<plugin>.<name>`) that a menu action of the
   * plugin names, with the action's arguments; returns a stop. A command
   * `<plugin>.<window>.<name>` opens the plugin's tool window `<window>` first, and waits for
   * its module to take it.
   */
  onCommand(command: string, handler: (args: unknown) => void): () => void;
  /**
   * Shows a three-way merge: `ours` and `theirs` side by side with the result between them,
   * starting as what both changed from `base`. Resolves with the text the user applied, or
   * null when they cancelled. Rejects with `merge.invalid` when a version has no text.
   */
  showMerge(request: {
    title?: string;
    ours: { title?: string; text: string };
    base: { title?: string; text: string };
    theirs: { title?: string; text: string };
  }): Promise<string | null>;
}

/** The file of a tab, for the component of a `fileEditor` module, which gets it as `file`. */
export interface FileEditorFile {
  path: string;
  name: string;
  /** A file that cannot be changed. */
  readonly: boolean;
  /** Its text as it is now, changes not saved included. */
  text(): string;
  /**
   * Makes `text` the file's text; it is not saved. Changes made one after the other with the
   * same `group` are undone together.
   */
  setText(text: string, group?: string): void;
  /** Calls `listener` when something else changed the text, such as undoing; returns a stop. */
  onText(listener: () => void): () => void;
  /**
   * Calls `listener` once no tab of the window has the file open any more. Showing its text
   * instead takes the component away, but does not close it.
   */
  onClosed(listener: () => void): () => void;
  /**
   * Takes the window's editor commands (`undo`, `expandSelection`, …) while the tab is the active
   * one: true for one carried out. Undoing and redoing the text is done without it.
   */
  onCommand(handler: (command: string) => boolean): () => void;
}

/**
 * A file that is not text, for the component of a `fileEditor` module with `binary = true`. The
 * component gets another one when the file changed on disk.
 */
export interface BinaryFile {
  path: string;
  name: string;
  /** How many bytes it had when it was opened. */
  size: number;
  /**
   * Its bytes from `from` on, as many as there are up to `length`, which may be 1 MiB; rejects
   * with an `Error` whose message can be shown.
   */
  bytes(from: number, length: number): Promise<Uint8Array>;
  /**
   * The files in it when it is a ZIP archive; rejects as `bytes` does. `root` with a file's
   * name after it is a path for `openFile`.
   */
  entries(): Promise<{ root: string; entries: ArchiveEntry[] }>;
}

/** A file of an archive: its name, size, packed size, when it was written, and whether it has a password. */
export type ArchiveEntry = [name: string, size: number, packed: number, written: [year: number, month: number, day: number, hour: number, minute: number] | null, locked: boolean];

/**
 * What the `define` of a `fileEditor`'s `textModule` gives, instead of a component: the text of
 * a file that is not text, for the AI to read. It rejects with an `Error` whose message can be
 * shown when there is none.
 */
export type ReadText = (file: BinaryFile) => Promise<string>;

/** What a `codeBlock` module makes of a block's text: an SVG and its size in pixels. */
export interface Drawing {
  svg: string;
  width: number;
  height: number;
}

/**
 * What the `define` of a `codeBlock` module gives, instead of a component. It rejects with an
 * `Error` whose message can be shown. The SVG is shown as a picture: nothing in it runs or loads.
 */
export type DrawBlock = (text: string, look: { dark: boolean }) => Promise<Drawing>;

export type ModuleDefine = (sdk: PluginUiSdk) => ComponentType;

/** Why a module could not be used. */
export class ModuleError extends Error {
  readonly code: string;

  constructor(code: string, cause?: unknown) {
    super(code, { cause });
    this.code = code;
  }
}

/** Imports the module at `url` and asks it for its component. */
export async function loadModule(
  url: string,
  sdk: PluginUiSdk,
  importer: (url: string) => Promise<unknown> = (u) => import(/* @vite-ignore */ u),
): Promise<ComponentType> {
  let module: unknown;
  try {
    module = await importer(url);
  } catch (reason) {
    throw new ModuleError("plugin.ui-module.load-failed", reason);
  }
  const define = (module as { default?: unknown } | null)?.default;
  if (typeof define !== "function") throw new ModuleError("plugin.ui-module.no-default-export");
  let component: unknown;
  try {
    component = (define as ModuleDefine)(sdk);
  } catch (reason) {
    throw new ModuleError("plugin.ui-module.define-failed", reason);
  }
  if (typeof component !== "function") throw new ModuleError("plugin.ui-module.no-component");
  return component as ComponentType;
}
