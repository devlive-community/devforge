// The files shown and edited lately, and the bookmarks of the project; the core keeps both.

import type { Bookmark, ChangedParams } from "@devforge/editor";
import { toast } from "@devforge/ui";
import { create } from "zustand";

import { core } from "../dfp.ts";
import { activeTab, allTabs } from "../editor/layout.ts";
import { useEditor, windowLabel } from "../editor/store.ts";
import { errorText } from "../errors.ts";
import type { BookmarkedFile, RecentFile } from "./rows.ts";

type List = "recent" | "bookmarks";

interface VisitedStore {
  /** The list on screen. */
  open: List | null;
  /** Whether only edited files are listed. */
  edited: boolean;
  files: RecentFile[];
  bookmarked: BookmarkedFile[];
}

export const useVisited = create<VisitedStore>()(() => ({ open: null, edited: false, files: [], bookmarked: [] }));

/** How long a file's bookmarks rest before they go to the core, so typing sends them once. */
const SEND_PAUSE_MS = 250;
const sending = new Map<string, ReturnType<typeof setTimeout>>();
/** How often a file being typed in is noted, at most. */
const EDIT_PAUSE_MS = 10_000;
const noted = new Map<string, number>();

async function call<T>(method: string, params: unknown = null): Promise<T | undefined> {
  const client = await core();
  return client?.request<T>(method, params);
}

const complain = (reason: unknown) => void toast({ title: errorText(reason), tone: "danger" });

/** What is remembered is not worth a message when it cannot be. */
const note = (path: string, edited: boolean) => void call("recentFiles/note", { path, edited }).catch((reason) => console.warn("recentFiles/note", reason));

async function loadBookmarks(): Promise<void> {
  const bookmarked = await call<BookmarkedFile[]>("bookmarks/list");
  // Newer changes are on their way: the answer would undo them for a moment.
  if (bookmarked && sending.size === 0) useVisited.setState({ bookmarked });
}

export function bookmarksOf(path: string): Bookmark[] {
  return useVisited.getState().bookmarked.find((file) => file.path === path)?.items ?? NONE;
}
const NONE: Bookmark[] = [];

/** Sets the bookmarks of `path`: shown at once, sent to the core after a pause. */
export function setFileBookmarks(path: string, items: Bookmark[]): void {
  useVisited.setState(({ bookmarked }) => {
    const known = bookmarked.find((file) => file.path === path);
    // The core gives a new file its name and folder in a moment.
    const file = known ? { ...known, items } : { path, name: path.split(/[\\/]/).at(-1) ?? path, folder: "", exists: true, items };
    const others = bookmarked.filter((other) => other.path !== path);
    return { bookmarked: items.length > 0 ? [...others, file].sort((a, b) => (a.path < b.path ? -1 : 1)) : others };
  });
  clearTimeout(sending.get(path));
  sending.set(
    path,
    setTimeout(() => {
      sending.delete(path);
      call("bookmarks/set", { path, items }).catch(complain);
    }, SEND_PAUSE_MS),
  );
}

/** Shows `list` with what it holds now: complete from its first frame. */
async function show(list: List): Promise<void> {
  const { open, edited } = useVisited.getState();
  if (open === "recent" && list === "recent") {
    // Asked for again while it shows, it narrows to edited files, or widens.
    useVisited.setState({ edited: !edited });
    return;
  }
  try {
    if (list === "recent") {
      const files = await call<RecentFile[]>("recentFiles/list");
      if (files) useVisited.setState({ files, edited: false, open: list });
    } else {
      await loadBookmarks();
      useVisited.setState({ open: list });
    }
  } catch (reason) {
    complain(reason);
  }
}

/** Follows the files shown and typed in, the bookmarks, and the menu's requests. */
export async function connectVisited(): Promise<void> {
  const client = await core();
  if (!client) return;
  client.subscribe("visited/open", (params) => void show((params as { list: List }).list));
  client.subscribe("bookmarks/changed", () => void loadBookmarks().catch(() => {}));
  const prefix = `${windowLabel()}:`;
  client.subscribe("document/changed", (params) => {
    const { id, source } = params as ChangedParams;
    if (!source?.startsWith(prefix)) return;
    const path = allTabs(useEditor.getState().layout).find((tab) => tab.document.id === id)?.document.path;
    if (!path || Date.now() - (noted.get(path) ?? 0) < EDIT_PAUSE_MS) return;
    noted.set(path, Date.now());
    note(path, true);
  });
  let shown = activeTab(useEditor.getState().layout)?.document.path;
  useEditor.subscribe(({ layout }) => {
    const path = activeTab(layout)?.document.path;
    if (path === shown) return;
    shown = path;
    if (path) note(path, false);
  });
  if (shown) note(shown, false);
  await loadBookmarks().catch((reason) => console.warn("bookmarks/list", reason));
}
