// Select in Project View: the tool window whose tree shows the project's files (a tree with
// `reveal`) opens, and the tree opens the folders down to the file and selects it.

import { revealPath, type ViewNode } from "@devforge/plugin-ui";
import { toast } from "@devforge/ui";

import { core } from "../dfp.ts";
import i18n from "../i18n.ts";
import { useWorkbench } from "./store.ts";

/** Whether `node` has a tree that reveals files. */
function reveals(node: ViewNode): boolean {
  switch (node.type) {
    case "tree":
      return Boolean(node.reveal);
    case "column":
    case "row":
      return node.children.some(reveals);
    case "tabs":
      return node.tabs.some((tab) => reveals(tab.content));
    default:
      return false;
  }
}

/** Each tool window's view, once asked. */
const views = new Map<string, ViewNode | null>();

/** Shows the file at `path` in the tree that shows the project's files. */
export async function selectInProject(path: string): Promise<void> {
  const client = await core();
  if (!client) return;
  const { toolWindows } = useWorkbench.getState();
  for (const window of toolWindows.filter((w) => w.hasView)) {
    let root = views.get(window.id);
    if (root === undefined) {
      root = await client.request<{ root: ViewNode }>("views/get", { view: window.id }).then(
        (info) => info.root,
        () => null,
      );
      views.set(window.id, root);
    }
    if (!root || !reveals(root)) continue;
    const { layout, setLayout } = useWorkbench.getState();
    if (layout[window.anchor].open !== window.id) {
      setLayout({ ...layout, [window.anchor]: { ...layout[window.anchor], open: window.id } });
    }
    revealPath(path);
    return;
  }
  toast({ title: i18n.t("editor.noFileTree") });
}
