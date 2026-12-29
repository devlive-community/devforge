import type { Tab } from "./layout.ts";

/**
 * Whether the editor of `tab` may take the keys once it shows. Not when it only follows what is
 * chosen in a tree: the keys go on choosing there, and copy or delete what is chosen.
 */
export function mayTakeFocus(tab: Pick<Tab, "preview">): boolean {
  return !(tab.preview && document.activeElement?.closest('[role="tree"]'));
}
