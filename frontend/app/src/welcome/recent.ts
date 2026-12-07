// Recently opened projects, as the core lists them (crates/app/devforge-desktop/src/recent.rs).

import { toast } from "@devforge/ui";
import { create } from "zustand";

import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";
import type { ProjectInfo } from "../boot.ts";

export interface RecentProject {
  path: string;
  name: string;
  displayPath: string;
  openedAt: number;
  pinned: boolean;
  exists: boolean;
}

interface RecentStore {
  query: string;
  projects: RecentProject[];
  /** Whether the first answer arrived, so the page never flashes the empty state. */
  loaded: boolean;
  setQuery(query: string): void;
}

export const useRecent = create<RecentStore>()((set) => ({
  query: "",
  projects: [],
  loaded: false,
  setQuery(query) {
    set({ query });
    void refresh();
  },
}));

async function refresh(): Promise<void> {
  const client = await core();
  if (!client) {
    useRecent.setState({ loaded: true });
    return;
  }
  const query = useRecent.getState().query;
  try {
    const projects = await client.request<RecentProject[]>("recentProjects/list", { query });
    // A later query may have been sent meanwhile; keep only the answer to the current one.
    if (useRecent.getState().query === query) useRecent.setState({ projects, loaded: true });
  } catch (reason) {
    useRecent.setState({ loaded: true });
    toast({ title: errorText(reason), tone: "danger" });
  }
}

/** Loads the list and follows its changes. */
export async function connectRecent(): Promise<void> {
  const client = await core();
  client?.subscribe("recentProjects/changed", () => void refresh());
  await refresh();
}

async function call<T>(method: string, params: unknown): Promise<T | undefined> {
  const client = await core();
  if (!client) return undefined;
  try {
    return await client.request<T>(method, params);
  } catch (reason) {
    toast({ title: errorText(reason), tone: "danger" });
    return undefined;
  }
}

export const openProject = (path: string) => call<ProjectInfo>("project/open", { path });
export const pickAndOpenProject = () => call<{ project: ProjectInfo | null }>("project/pickAndOpen", null);
export const removeRecent = (path: string) => call<null>("recentProjects/remove", { path });
export const setPinned = (path: string, pinned: boolean) => call<null>("recentProjects/setPinned", { path, pinned });
