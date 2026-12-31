// This window's editors: tabs and splits (layout.ts) over documents the core owns, and the
// routing of the core's document notifications to every editor showing a document.

import { undoRefactoring } from "../refactor/store.ts";
import type { ChangedParams, DecorationLayers, DocumentInfo, DocumentSync, LayerParams, MacroStep, OutlineNode, TextFormat } from "@devforge/editor";
import type { DfpError } from "@devforge/protocol";
import { toast } from "@devforge/ui";
import i18next from "i18next";
import { create } from "zustand";

import { boot } from "../boot.ts";
import { compareWithClipboard, compareWithFile, compareWithFolder } from "../compare/store.ts";
import { core } from "../dfp.ts";
import { playLast, showMacros, toggleRecording } from "../macros/store.ts";
import { newScratch, showScratches } from "../scratches/store.ts";
import { errorText, pluginErrorMessage } from "../errors.ts";
import { pageLabel } from "../shell.ts";
import i18n, { hasPluginText, pluginText } from "../i18n.ts";
import { isPicture } from "../preview/kinds.ts";
import { useWorkbench } from "../workbench/store.ts";
import { selectInProject } from "../workbench/selectIn.ts";
import { changed, saveLeft, watchLeaving, type Left } from "./autosave.ts";
import { remember, takeLast, type ClosedFile } from "./closed.ts";
import { showFileStructure } from "./FileStructure.tsx";
import { useSettings } from "../settings/store.ts";
import { wayFor } from "./fileKinds.ts";
import { askWay, FILE_TYPES } from "./openWith.ts";
import { requestReveal, type Position } from "./reveals.ts";
import { actAfter, saved, whileSaving } from "./saving.ts";
import {
  activate,
  activeTab,
  allTabs,
  close,
  focusGroup,
  fromSaved,
  initial,
  isPictureTab,
  isSaved,
  moveTab,
  moveToSide,
  open,
  pin,
  pinDocument,
  reformatDocument,
  relocateDocument,
  setRatio,
  split,
  tabsToClose,
  toSaved,
  type Direction,
  type EditorLayout,
  type Outcome,
  type Side,
  type Tab,
} from "./layout.ts";

/** A tab waiting for the user to decide what happens to its unsaved changes. */
export interface PendingClose {
  groupId: string;
  tab: Tab;
}

interface EditorStore {
  layout: EditorLayout;
  /** Unsaved changes, by document id. */
  dirty: Record<number, boolean>;
  pendingClose: PendingClose | null;
}

let counter = 0;
const nextId = (prefix: string) => `${prefix}${++counter}`;

export const useEditor = create<EditorStore>()(() => ({
  layout: initial(nextId("g")),
  dirty: {},
  pendingClose: null,
}));

/** This window's label. */
export function windowLabel(): string {
  return pageLabel();
}

/** What the core names as the source of `tab`'s edits. */
export function editorSource(tab: Tab): string {
  return `${windowLabel()}:${tab.key}`;
}

/** What each editor on screen takes from the core, by document id. */
interface Receiver {
  sync: DocumentSync;
  layers: DecorationLayers;
  /** What the document's language servers can do changed. */
  languageChanged?: () => void;
}

const receivers = new Map<number, Set<Receiver>>();

/** Routes the core's notifications for document `id` to an editor until the returned call. */
export function attachEditor(id: number, receiver: Receiver): () => void {
  let set = receivers.get(id);
  if (!set) {
    set = new Set();
    receivers.set(id, set);
  }
  set.add(receiver);
  return () => {
    set.delete(receiver);
    if (set.size === 0) receivers.delete(id);
  };
}

/** Gives a new editor the layers the core already has for its document. */
export async function loadDecorations(id: number, layers: DecorationLayers): Promise<void> {
  const client = await core();
  if (!client) return;
  try {
    for (const params of await client.request<LayerParams[]>("decorations/get", { id })) layers.apply(params);
  } catch (reason) {
    console.warn("loading decorations failed", reason);
  }
}

function update(change: (layout: EditorLayout) => EditorLayout): void {
  useEditor.setState((state) => ({ layout: change(state.layout) }));
}

export async function request<T>(method: string, params: unknown): Promise<T | undefined> {
  const client = await core();
  if (!client) return undefined;
  try {
    return await client.request<T>(method, params);
  } catch (reason) {
    toast({ title: errorText(reason), tone: "danger" });
    return undefined;
  }
}

/** A request whose failure is expected and not worth telling the user about. */
async function quietRequest<T>(method: string, params: unknown): Promise<T | undefined> {
  const client = await core();
  if (!client) return undefined;
  try {
    return await client.request<T>(method, params);
  } catch (reason) {
    console.warn(method, reason);
    return undefined;
  }
}

/** Releases the documents of tabs that left the screen. */
function release(tabs: Tab[]): void {
  for (const tab of tabs) if (!isPictureTab(tab)) void request("document/close", { id: tab.document.id });
}

/** The numbers of the pictures and binary files shown so far, by path; below zero, which no document's is. */
const pictures = new Map<string, number>();

function pictureDocument(path: string): DocumentInfo {
  const id = pictures.get(path) ?? -1 - pictures.size;
  pictures.set(path, id);
  const name = path.slice(Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\")) + 1);
  return { id, path, name, version: 0, text: "", dirty: false, lossy: false, readonly: true, views: [] };
}

async function newTab(path: string, preview: boolean, quiet = false, asText = false, ask = false): Promise<Tab | undefined> {
  const way = wayFor(useSettings.getState().values[FILE_TYPES], path);
  if (isPicture(path) && (way === null || (way === "system" && !ask))) return { key: nextId("t"), document: pictureDocument(path), preview };
  const client = await core();
  if (!client) return undefined;
  let document: DocumentInfo;
  try {
    document = await client.request<DocumentInfo>("document/open", { path, asText, ask });
  } catch (reason) {
    const error = reason as Partial<DfpError> | null;
    if (error?.code === "document.binary")
      return { key: nextId("t"), document: pictureDocument(path), preview, binary: Number(error.params?.["size"] ?? 0) };
    if (error?.code === "document.outside") {
      await request("files/openOutside", { path });
      return undefined;
    }
    if (error?.code === "document.unknown-kind") return (await askWay(path)) === null ? undefined : newTab(path, false, quiet, false, true);
    if (quiet) console.warn("document/open", reason);
    else toast({ title: errorText(reason), tone: "danger" });
    return undefined;
  }
  useEditor.setState((state) => ({ dirty: { ...state.dirty, [document.id]: document.dirty } }));
  return { key: nextId("t"), document, preview };
}

/** What an editor on screen does for the window's editor commands. */
export interface EditorCommands {
  /** Runs `expandSelection` or `shrinkSelection`. */
  run(command: string): boolean;
  outline(): OutlineNode[];
  goTo(pos: number): void;
  /** The text as edited and the cursor's line, counted from 0. */
  place(): { text: string; line: number };
  /** The selected text and its first and last lines, counted from 0; null when nothing is selected. */
  selection(): { text: string; from: number; to: number } | null;
  /** Whether typing has not reached the core yet. */
  unsent(): boolean;
  /** Waits until it has, for a while. */
  settle(): Promise<unknown>;
  /** The version of the text the core has, without what is unsent. */
  version(): number;
  focus(): void;
  /** Plays a macro at the cursor; false when the text cannot be changed. */
  playMacro(steps: readonly MacroStep[], times: number, clipboard: string | null): boolean;
}

/** The commands of each mounted editor, by tab key. */
const commanders = new Map<string, EditorCommands>();

/** Lets the editor of tab `key` take the window's editor commands until the returned call. */
export function attachCommands(key: string, commands: EditorCommands): () => void {
  commanders.set(key, commands);
  return () => {
    if (commanders.get(key) === commands) commanders.delete(key);
  };
}

/**
 * Waits until what was typed in the editors has reached the core, which saves, builds and runs
 * its own text; of the tabs `keys`, or of all. Gives the tabs that had to be waited for.
 */
export async function sendTyping(keys?: readonly string[]): Promise<Set<string>> {
  const waiting = [...commanders].filter(([key, editor]) => (!keys || keys.includes(key)) && editor.unsent());
  await Promise.all(waiting.map(([, editor]) => editor.settle()));
  return new Set(waiting.map(([key]) => key));
}

/** The documents of `tabs` as the user leaves them now. */
function leftTabs(tabs: readonly Tab[]): Left[] {
  return tabs.map(({ key, document }) => {
    const editor = commanders.get(key);
    if (!editor) return { id: document.id };
    // What is unsent belongs to it.
    const version = editor.unsent() ? undefined : editor.version();
    return { id: document.id, version: () => version ?? editor.version() };
  });
}

/** Commands on the file's uncommitted changes, which say so when it has none. */
const CHANGE_COMMANDS = new Set(["nextChange", "previousChange", "rollbackChanges"]);

/** The commands of the editor of the active tab, if it has one on screen. */
export function activeCommands(): EditorCommands | undefined {
  const tab = activeTab(useEditor.getState().layout);
  return tab ? commanders.get(tab.key) : undefined;
}

/**
 * Opens `path` in the active group; a preview is replaced by the next preview. Gives whether it
 * could be opened; `quiet`: without telling the user when not.
 */
export async function openFile(path: string, options: { preview?: boolean; reveal?: Position; quiet?: boolean } = {}): Promise<boolean> {
  // Only a file the user picked is asked about, not one shown for a place in it.
  const tab = await newTab(path, options.preview ?? false, options.quiet, false, !options.quiet && !options.reveal);
  if (!tab) return false;
  const outcome = open(useEditor.getState().layout, tab);
  useEditor.setState({ layout: outcome.layout });
  release(outcome.closed);
  const shown = activeTab(outcome.layout);
  if (options.reveal && shown) requestReveal(shown.key, options.reveal);
  return true;
}

/** Shows the text of the binary file of tab `key` in its place, whatever it looks like. */
export async function openAsText(groupId: string, key: string): Promise<void> {
  const old = useEditor.getState().layout.groups[groupId]?.tabs.find((tab) => tab.key === key);
  const tab = old && (await newTab(old.document.path, false, false, true));
  if (tab) swapTab(groupId, key, tab);
}

/** Asks how to open files such as the one at `path`, and shows it so. */
async function openWith(path: string): Promise<void> {
  const shown = allTabs(useEditor.getState().layout).some((tab) => tab.document.path === path);
  const way = await askWay(path);
  // Open tabs follow the setting.
  if (way !== null && (!shown || way === "system")) await openFile(path);
}

/** Shows the open files whose kind is opened another way in `now` than in `before` that way. */
async function followFileTypes(before: unknown, now: unknown): Promise<void> {
  for (const [groupId, group] of Object.entries(useEditor.getState().layout.groups)) {
    for (const tab of group.tabs) {
      const { path, id } = tab.document;
      const way = wayFor(now, path);
      if (way === wayFor(before, path) || way === "system") continue;
      await sendTyping([tab.key]);
      if (way === "bytes" && useEditor.getState().dirty[id]) {
        toast({ title: i18n.t("errors.document.dirty"), description: path, tone: "warning" });
        continue;
      }
      const next = await newTab(path, tab.preview);
      if (!next) continue;
      swapTab(groupId, tab.key, next);
      release([tab]);
    }
  }
}

function swapTab(groupId: string, key: string, tab: Tab): void {
  update((layout) => {
    const group = layout.groups[groupId];
    if (!group) return layout;
    const tabs = group.tabs.map((open) => (open.key === key ? tab : open));
    return { ...layout, groups: { ...layout.groups, [groupId]: { ...group, tabs, active: group.active === key ? tab.key : group.active } } };
  });
}

/** Shows the active tab's file again next to it. */
export async function splitActive(direction: Direction): Promise<void> {
  const layout = useEditor.getState().layout;
  const current = activeTab(layout);
  if (!current) return;
  const tab = await newTab(current.document.path, false);
  if (!tab) return;
  update((latest) => split(latest, layout.activeGroup, direction, { group: nextId("g"), split: nextId("s") }, tab));
}

export const activateTab = (groupId: string, key: string) => update((layout) => activate(layout, groupId, key));
export const pinTab = (groupId: string, key: string) => update((layout) => pin(layout, groupId, key));
export const focusEditorGroup = (groupId: string) => update((layout) => focusGroup(layout, groupId));
export const resizeSplit = (id: string, ratio: number) => update((layout) => setRatio(layout, id, ratio));

/** The tab being dragged, if any. */
export const useDraggedTab = create<{ tab: { group: string; key: string } | null }>()(() => ({ tab: null }));

/**
 * Moves the tab dragged as `change` says. Its editor may be made anew elsewhere, so what was
 * typed goes to the core first, and the cursor's line is shown again.
 */
async function moveDragged(change: (layout: EditorLayout, from: string, key: string) => Outcome): Promise<void> {
  const dragged = useDraggedTab.getState().tab;
  useDraggedTab.setState({ tab: null });
  if (!dragged) return;
  await sendTyping([dragged.key]);
  const line = commanders.get(dragged.key)?.place().line;
  const before = useEditor.getState().layout;
  const outcome = change(before, dragged.group, dragged.key);
  if (outcome.layout === before) return;
  useEditor.setState({ layout: outcome.layout });
  release(outcome.closed);
  const stays = outcome.layout.groups[dragged.group]?.tabs.some((tab) => tab.key === dragged.key);
  const shown = activeTab(outcome.layout);
  if (!stays && shown && line !== undefined) requestReveal(shown.key, { line, from: 0, to: 0 });
}

/** Drops the tab dragged before the tab at `index` of group `to`; at its end without one. */
export const dropTab = (to: string, index = Infinity) => moveDragged((layout, from, key) => moveTab(layout, from, key, to, index));

/** Drops the tab dragged into a new group on `side` of group `to`. */
export const dropTabBeside = (to: string, side: Side) =>
  moveDragged((layout, from, key) => ({
    layout: moveToSide(layout, from, key, to, side, { group: nextId("g"), split: nextId("s") }),
    closed: [],
  }));

/**
 * Whether closing `tab` would drop unsaved changes: no other tab here shows its document.
 * `typed`: tabs typed in just now, which the core may not have called changed yet.
 */
function losesChanges(state: EditorStore, tab: Tab, typed: ReadonlySet<string>): boolean {
  if (!state.dirty[tab.document.id] && !typed.has(tab.key)) return false;
  return !allTabs(state.layout).some((other) => other.key !== tab.key && other.document.id === tab.document.id);
}

/** The files whose tabs the user closed, the last one at the end. */
let closedFiles: ClosedFile[] = [];

/** Closes the tab as the user wants it, so that it can be opened again. */
function closeForNow(groupId: string, tab: Tab): void {
  const line = commanders.get(tab.key)?.place().line;
  closedFiles = remember(closedFiles, { path: tab.document.path, ...(line === undefined ? {} : { line }) });
  const outcome = close(useEditor.getState().layout, groupId, tab.key);
  useEditor.setState({ layout: outcome.layout });
  release(outcome.closed);
}

/** Opens the file closed last again, at its line; files that are gone are passed over. */
export async function reopenClosed(): Promise<void> {
  for (;;) {
    const open = new Set(allTabs(useEditor.getState().layout).map((tab) => tab.document.path));
    const { file, rest } = takeLast(closedFiles, open);
    closedFiles = rest;
    if (!file) {
      toast({ title: i18n.t("editor.noClosedTabs") });
      return;
    }
    const { path, line } = file;
    if (await openFile(path, { quiet: true, ...(line === undefined ? {} : { reveal: { line, from: 0, to: 0 } }) })) return;
  }
}

/** Saves the documents of tabs about to close where that is done without asking; gives the tabs of `typed` that may still be unsaved. */
async function saveClosing(groupId: string, keys: readonly string[], typed: Set<string>): Promise<Set<string>> {
  const { layout, dirty } = useEditor.getState();
  const unsaved = (layout.groups[groupId]?.tabs ?? []).filter((tab) => keys.includes(tab.key) && (dirty[tab.document.id] || typed.has(tab.key)));
  if (unsaved.length === 0) return typed;
  await saveLeft(() => Promise.resolve(), unsaved.map((tab) => ({ id: tab.document.id })));
  const now = useEditor.getState().dirty;
  return new Set(unsaved.filter((tab) => typed.has(tab.key) && now[tab.document.id] !== false).map((tab) => tab.key));
}

/** Closes a tab, first asking what to do with unsaved changes it would take along. */
export async function closeTab(groupId: string, key: string): Promise<void> {
  await saved();
  let typed = await sendTyping([key]);
  typed = await saveClosing(groupId, [key], typed);
  const state = useEditor.getState();
  const tab = state.layout.groups[groupId]?.tabs.find((t) => t.key === key);
  if (!tab) return;
  if (losesChanges(state, tab, typed)) {
    useEditor.setState({ pendingClose: { groupId, tab } });
    return;
  }
  closeForNow(groupId, tab);
}

/**
 * Closes the tabs `keys` of a group. Those whose unsaved changes would go along stay open, and
 * the first of them is asked about.
 */
export async function closeTabs(groupId: string, keys: string[]): Promise<void> {
  await saved();
  let typed = await sendTyping(keys);
  typed = await saveClosing(groupId, keys, typed);
  let asked = false;
  for (const key of keys) {
    const state = useEditor.getState();
    const tab = state.layout.groups[groupId]?.tabs.find((t) => t.key === key);
    if (!tab) continue;
    if (losesChanges(state, tab, typed)) {
      if (!asked) useEditor.setState({ pendingClose: { groupId, tab } });
      asked = true;
      continue;
    }
    closeForNow(groupId, tab);
  }
}

/** Answers the question about unsaved changes. */
export async function resolvePendingClose(choice: "save" | "discard" | "cancel"): Promise<void> {
  const pending = useEditor.getState().pendingClose;
  useEditor.setState({ pendingClose: null });
  if (!pending || choice === "cancel") return;
  if (choice === "save") {
    const saved = await request<null>("document/save", { id: pending.tab.document.id });
    if (saved === undefined) return;
  }
  closeForNow(pending.groupId, pending.tab);
}

/** Puts `text` on the clipboard and says so. */
async function copyText(text: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
    toast({ title: i18n.t("editor.pathCopied") });
  } catch (reason) {
    toast({ title: errorText(reason), tone: "danger" });
  }
}

/** Calls a `document/*` method on document `id`, reporting failures. */
export async function documentCall(method: string, id: number): Promise<void> {
  await request(method, { id });
}

/** What `editor/session` answers (hot_exit.rs). */
interface Session {
  layout: unknown;
  /** Files with unsaved changes kept from the last run. */
  unsaved: string[];
}

/** How often a changing layout is kept, at most. */
const SAVE_DELAY_MS = 500;

/** Whether the last run's layout came back; nothing is kept over it before. */
let restored = false;
let saveTimer: ReturnType<typeof setTimeout> | undefined;
/** Whether the layout changed since it was last kept. */
let unsavedLayout = false;

/** Keeps the layout at once, as the window may close next, and then once per pause while it changes. */
function scheduleSave(): void {
  if (!restored) return;
  if (saveTimer !== undefined) {
    unsavedLayout = true;
    return;
  }
  unsavedLayout = false;
  void quietRequest("editor/saveSession", { layout: toSaved(useEditor.getState().layout) });
  saveTimer = setTimeout(() => {
    saveTimer = undefined;
    if (unsavedLayout) scheduleSave();
  }, SAVE_DELAY_MS);
}

/**
 * Brings back the tabs of the last run, and every file whose unsaved changes were kept (the
 * core opens those with their changes). Files that are gone are left out.
 */
async function restoreSession(): Promise<void> {
  try {
    const session = await quietRequest<Session>("editor/session", null);
    if (!session) return;
    const saved = isSaved(session.layout) ? session.layout : null;
    const tabs: Tab[][] = [];
    for (const group of saved?.groups ?? []) {
      const opened: Tab[] = [];
      for (const kept of group.tabs) {
        const tab = await newTab(kept.path, kept.preview, true);
        if (tab) opened.push(tab);
      }
      tabs.push(opened);
    }
    let layout = saved ? fromSaved(saved, tabs, () => nextId("r")) : useEditor.getState().layout;
    const extra: Tab[] = [];
    for (const path of session.unsaved) {
      if (allTabs(layout).some((tab) => tab.document.path === path)) continue;
      const tab = await newTab(path, false, true);
      if (!tab) continue;
      const outcome = open(layout, tab);
      layout = outcome.layout;
      extra.push(...outcome.closed);
    }
    release(extra);
    const current = useEditor.getState().layout;
    if (allTabs(current).length > 0) {
      // The user opened files meanwhile; their tabs stay and the old ones are let go.
      release(allTabs(layout));
      return;
    }
    useEditor.setState({ layout });
  } finally {
    restored = true;
    // Files opened meanwhile were not kept yet.
    if (allTabs(useEditor.getState().layout).length > 0) scheduleSave();
  }
}

/** Follows the core's document notifications and its requests to open files. */
export async function connectEditor(): Promise<void> {
  const client = await core();
  if (!client) return;
  const prefix = `${windowLabel()}:`;
  client.subscribe("editor/open", (params) => {
    const { path, preview } = (params ?? {}) as { path?: unknown; preview?: unknown };
    if (typeof path === "string") void openFile(path, { preview: preview === true });
  });
  client.subscribe("editor/command", (params) => {
    const { command, args } = (params ?? {}) as {
      command?: unknown;
      args?: { group?: string; tab?: string; path?: string; item?: { path?: unknown } } | null;
    };
    const layout = useEditor.getState().layout;
    // A tab's context menu names its tab; otherwise the active one.
    const groupId = args?.group && layout.groups[args.group] ? args.group : layout.activeGroup;
    const tabKey = args?.tab ?? activeTab(layout, groupId)?.key;
    if (command === "closeTab") {
      if (tabKey) void closeTab(groupId, tabKey);
    } else if (command === "closeOtherTabs" || command === "closeTabsToRight" || command === "closeAllTabs") {
      const group = layout.groups[groupId];
      const which = command === "closeOtherTabs" ? "others" : command === "closeTabsToRight" ? "right" : "all";
      if (!group || !tabKey) return;
      const closing = tabsToClose(group, tabKey, which);
      if (closing.length > 0) void closeTabs(groupId, closing);
      else toast({ title: i18n.t("editor.noTabsToClose") });
    } else if (command === "reopenClosedTab") {
      void reopenClosed();
    } else if (command === "selectInProject") {
      const path = args?.path ?? (tabKey ? layout.groups[groupId]?.tabs.find((t) => t.key === tabKey)?.document.path : undefined);
      if (path) void selectInProject(path);
    } else if (command === "openWith") {
      const itemPath = typeof args?.item?.path === "string" ? args.item.path : undefined;
      const path = args?.path ?? itemPath ?? (tabKey ? layout.groups[groupId]?.tabs.find((t) => t.key === tabKey)?.document.path : undefined);
      if (path) void openWith(path);
    } else if (command === "copyPath") {
      const itemPath = typeof args?.item?.path === "string" ? args.item.path : undefined;
      const path = args?.path ?? itemPath ?? (tabKey ? layout.groups[groupId]?.tabs.find((t) => t.key === tabKey)?.document.path : undefined);
      if (path) void copyText(path);
    } else if ((command === "splitRight" || command === "splitDown") && args?.tab && tabKey) {
      activateTab(groupId, tabKey);
      void splitActive(command === "splitRight" ? "row" : "column");
    } else if (command === "splitRight") {
      void splitActive("row");
    } else if (command === "splitDown") {
      void splitActive("column");
    } else if (command === "newScratch") {
      newScratch();
    } else if (command === "scratches") {
      void showScratches();
    } else if (command === "compareWithFile" || command === "compareWithClipboard") {
      const itemPath = typeof args?.item?.path === "string" ? args.item.path : undefined;
      const path = args?.path ?? itemPath ?? (tabKey ? layout.groups[groupId]?.tabs.find((t) => t.key === tabKey)?.document.path : undefined);
      // In the editor itself, what is selected is meant.
      const selected = args?.path || args?.tab || itemPath ? undefined : activeCommands()?.selection()?.text;
      if (!path) toast({ title: i18next.t("editor.noEditor") });
      else void (command === "compareWithFile" ? compareWithFile(path, selected) : compareWithClipboard(path, selected));
    } else if (command === "compareWithFolder") {
      const view = boot().view;
      const folder = typeof args?.item?.path === "string" ? args.item.path : view.kind === "project" ? view.project.path : null;
      if (folder) void compareWithFolder(folder);
    } else if (command === "macroRecord") {
      void toggleRecording();
    } else if (command === "macroPlay") {
      void playLast();
    } else if (command === "macros") {
      void showMacros();
    } else if (command === "focusMode") {
      useWorkbench.getState().toggleFocus();
    } else if (command === "fileStructure") {
      showFileStructure();
    } else if (command === "saveUnsent") {
      void whileSaving(sendTyping().then((typed) => typed.size > 0 && request("actions/run", { id: "platform.saveAll" })));
    } else if (command === "undoRefactoring") {
      void undoRefactoring();
    } else if (typeof command === "string") {
      // Every other command is the active editor's: it knows which ones it carries out.
      const editor = activeCommands();
      if (!editor) toast({ title: i18next.t("editor.noEditor") });
      else if (!editor.run(command) && CHANGE_COMMANDS.has(command)) toast({ title: i18next.t("editor.noChanges") });
    }
  });
  // A file moved to the trash: its tabs close (the core refuses it while changes are unsaved).
  client.subscribe("document/deleted", (params) => {
    const { id } = (params ?? {}) as { id?: number };
    if (typeof id !== "number") return;
    for (const group of Object.values(useEditor.getState().layout.groups)) {
      for (const tab of group.tabs.filter((t) => t.document.id === id)) {
        const outcome = close(useEditor.getState().layout, group.id, tab.key);
        useEditor.setState({ layout: outcome.layout });
        release(outcome.closed);
      }
    }
  });
  client.subscribe("document/changed", (params) => {
    const change = params as ChangedParams;
    for (const receiver of receivers.get(change.id) ?? []) receiver.sync.remote(change);
    if (change.dirty) changed(sendTyping);
    useEditor.setState((state) => ({
      dirty: { ...state.dirty, [change.id]: change.dirty },
      // Editing a preview keeps it.
      layout: change.source?.startsWith(prefix) ? pinDocument(state.layout, change.id) : state.layout,
    }));
  });
  // A refactoring moved the file of an open document: its tabs follow it.
  client.subscribe("document/moved", (params) => {
    const { id, path, name } = params as { id: number; path: string; name: string };
    useEditor.setState((state) => ({ layout: relocateDocument(state.layout, id, path, name) }));
  });
  // A document is stored another way: read as another encoding, or converted.
  client.subscribe("document/format", (params) => {
    const { id, format, lossy } = params as { id: number; format: TextFormat; lossy: boolean };
    useEditor.setState((state) => ({ layout: reformatDocument(state.layout, id, format, lossy) }));
  });
  client.subscribe("decorations/changed", (params) => {
    const layer = params as LayerParams;
    for (const receiver of receivers.get(layer.id) ?? []) receiver.layers.apply(layer);
  });
  // A language server of the project did not start: its plugin's name and why.
  client.subscribe("language/failed", (params) => {
    const { plugin, name, error } = params as { plugin: string; name: string; error: DfpError };
    const label = hasPluginText(plugin, name) ? pluginText(plugin, name, {}) : plugin;
    toast({
      title: i18n.t("editor.languageFailed", { name: label }),
      description: pluginErrorMessage(plugin, error),
      tone: "danger",
    });
  });
  client.subscribe("language/changed", (params) => {
    const id = (params as { id?: unknown } | null)?.id;
    if (typeof id !== "number") return;
    for (const receiver of receivers.get(id) ?? []) receiver.languageChanged?.();
  });
  client.subscribe("document/saved", (params) => {
    const id = (params as { id?: unknown } | null)?.id;
    if (typeof id === "number") useEditor.setState((state) => ({ dirty: { ...state.dirty, [id]: false } }));
  });
  useSettings.subscribe(({ values }, { values: before }) => {
    if (FILE_TYPES in before && values[FILE_TYPES] !== before[FILE_TYPES]) void followFileTypes(before[FILE_TYPES], values[FILE_TYPES]);
  });
  useEditor.subscribe((state, previous) => {
    if (state.layout === previous.layout) return;
    scheduleSave();
    const [left, now] = [activeTab(previous.layout), activeTab(state.layout)];
    // One saved while it was typed may still need its style, so the core is told of every one.
    if (left && left.document.id !== now?.document.id) void saveLeft(sendTyping, leftTabs([left]));
  });
  actAfter(sendTyping);
  watchLeaving(sendTyping, () => leftTabs(allTabs(useEditor.getState().layout)));
  await restoreSession();
}
