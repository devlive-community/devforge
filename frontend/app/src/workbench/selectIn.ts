// Select in Project View: the tool window whose tree shows the project's files (a tree with
// `reveal`) opens, and the tree opens the folders down to the file and selects it.

import { revealPath, type ViewNode } from "@devforge/plugin-ui";
import { toast } from "@devforge/ui";

import { core } from "../dfp.ts";
import i18n from "../i18n.ts";
import { openToolWindow } from "./openToolWindow.ts";
import { useWorkbench } from "./store.ts";

type TreeNode = Extract<ViewNode, { type: "tree" }>;

/** The tree of `node` that reveals files, if it has one. */
function revealing(node: ViewNode): TreeNode | null {
  const among = (nodes: ViewNode[]) => nodes.reduce<TreeNode | null>((found, one) => found ?? revealing(one), null);
  switch (node.type) {
    case "tree":
      return node.reveal ? node : null;
    case "column":
    case "row":
      return among(node.children);
    case "tabs":
      return among(node.tabs.map((tab) => tab.content));
    default:
      return null;
  }
}

/** The tree of files each tool window has, once asked. */
const trees = new Map<string, TreeNode | null>();

/** The tree with the project's files in the tool window `window`, if it has one. */
export async function fileTreeOf(window: string): Promise<TreeNode | null> {
  const known = trees.get(window);
  if (known !== undefined) return known;
  const client = await core();
  if (!client) return null;
  const found = await client.request<{ root: ViewNode }>("views/get", { view: window }).then(
    (info) => revealing(info.root),
    () => null,
  );
  trees.set(window, found);
  return found;
}

/** Shows the file at `path` in the tree that shows the project's files. */
export async function selectInProject(path: string): Promise<void> {
  const { toolWindows } = useWorkbench.getState();
  for (const window of toolWindows.filter((w) => w.hasView)) {
    if (!(await fileTreeOf(window.id))) continue;
    openToolWindow((w) => w.id === window.id);
    revealPath(path);
    return;
  }
  toast({ title: i18n.t("editor.noFileTree") });
}
