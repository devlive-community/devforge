// The workbench state on the page: what the core last said, plus the layout as the user is
// changing it. Every finished change goes to the core, which keeps the layout while the window
// is open, and is kept for the project (`views/saveState`), so the panels look the same when
// the project opens again.

import type { DfpClient } from "@devforge/protocol";
import { create } from "zustand";

import { core } from "../dfp.ts";
import { loadNamespaces } from "../i18n.ts";
import { DEFAULT_LAYOUT, adopt, focusedLayout, keptLayout, sameLayout, unfocusedLayout } from "./layout.ts";
import type { Layout, WorkbenchState } from "./types.ts";

interface WorkbenchStore extends WorkbenchState {
  /** Shows `layout` at once; `commit` also hands it to the core. */
  setLayout(layout: Layout, commit?: boolean): void;
  /** The layout focus mode took away and gives back; null outside of it. */
  unfocused: Layout | null;
  /** Leaves only the editors, or brings back what was around them. */
  toggleFocus(): void;
}

export const useWorkbench = create<WorkbenchStore>()((set, get) => ({
  toolWindows: [],
  statusBarWidgets: [],
  layout: DEFAULT_LAYOUT,
  setLayout(layout, commit = true) {
    set({ layout });
    if (commit) void save(layout);
  },
  unfocused: null,
  toggleFocus() {
    const { layout, unfocused, setLayout } = get();
    set({ unfocused: unfocused ? null : layout });
    setLayout(unfocused ? unfocusedLayout(layout, unfocused) : focusedLayout(layout));
  },
}));

/** Where the project keeps its layout among the states of views. */
const KEPT = "workbench#layout";

/**
 * The layout kept for the project, until it is all back: a panel whose window comes from a
 * plugin not up yet opens once the window is there. A change of the user's ends the wait.
 */
let wanted: Layout | null = null;

async function save(layout: Layout): Promise<void> {
  const client = await core();
  if (!client) return;
  wanted = null;
  // Focus mode ends with the window: the project keeps the layout it gives back.
  const kept = useWorkbench.getState().unfocused ?? layout;
  void client.request("views/saveState", { view: KEPT, state: kept }).catch(() => undefined);
  try {
    apply(client, await client.request<WorkbenchState>("workbench/setLayout", { layout }));
  } catch (reason) {
    console.warn("saving the layout failed", reason);
  }
}

/** Counts the states the core gave, so one that waited for its texts never hides a later one. */
let given = 0;

function apply(client: DfpClient, state: WorkbenchState): void {
  const plugins = [...state.toolWindows, ...state.statusBarWidgets].map((item) => item.plugin);
  const turn = ++given;
  void loadNamespaces(client, plugins).finally(() => {
    if (turn === given) useWorkbench.setState(state);
  });
  if (!wanted) return;
  const { layout, done } = adopt(wanted, state.layout, state.toolWindows);
  if (done) wanted = null;
  if (!sameLayout(layout, state.layout)) void restore(client, layout);
}

/** Hands the core a layout coming back, without keeping it for the project again. */
async function restore(client: DfpClient, layout: Layout): Promise<void> {
  try {
    const state = await client.request<WorkbenchState>("workbench/setLayout", { layout });
    // The core shows it otherwise (a window it does not take): asking again would not help.
    if (!sameLayout(state.layout, layout)) wanted = null;
    apply(client, state);
  } catch (reason) {
    wanted = null;
    console.warn("restoring the layout failed", reason);
  }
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
  wanted = keptLayout(await client.request("views/state", { view: KEPT }).catch(() => null));
  client.subscribe("workbench/changed", () => void refresh(client));
  await refresh(client);
}
