// The workbench state on the page: what the core last said, plus the layout as the user is
// changing it. Every finished change goes to the core, which keeps the layout.

import type { DfpClient } from "@devforge/protocol";
import { create } from "zustand";

import { core } from "../dfp.ts";
import { loadNamespaces } from "../i18n.ts";
import { DEFAULT_LAYOUT } from "./layout.ts";
import type { Layout, WorkbenchState } from "./types.ts";

interface WorkbenchStore extends WorkbenchState {
  /** Shows `layout` at once; `commit` also hands it to the core. */
  setLayout(layout: Layout, commit?: boolean): void;
}

export const useWorkbench = create<WorkbenchStore>()((set) => ({
  toolWindows: [],
  statusBarWidgets: [],
  layout: DEFAULT_LAYOUT,
  setLayout(layout, commit = true) {
    set({ layout });
    if (commit) void save(layout);
  },
}));

async function save(layout: Layout): Promise<void> {
  const client = await core();
  if (!client) return;
  try {
    apply(client, await client.request<WorkbenchState>("workbench/setLayout", { layout }));
  } catch (reason) {
    console.warn("saving the layout failed", reason);
  }
}

function apply(client: DfpClient, state: WorkbenchState): void {
  const plugins = [...state.toolWindows, ...state.statusBarWidgets].map((item) => item.plugin);
  void loadNamespaces(client, plugins).finally(() => useWorkbench.setState(state));
}

async function refresh(client: DfpClient): Promise<void> {
  try {
    apply(client, await client.request<WorkbenchState>("workbench/state"));
  } catch (reason) {
    console.warn("loading the workbench failed", reason);
  }
}

/** Loads the workbench from the core and follows its changes. */
export async function connectWorkbench(): Promise<void> {
  const client = await core();
  if (!client) return;
  client.subscribe("workbench/changed", () => void refresh(client));
  await refresh(client);
}
