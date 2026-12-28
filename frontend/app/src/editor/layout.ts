// Editor tabs and splits, as plain data so every change can be tested without a page.
//
// The editor area is a tree: leaves are groups of tabs, inner nodes split their space between
// two children side by side or one above the other. One group is active; new tabs open there.
// A preview tab shows a file in passing: opening another file in preview replaces it, and it
// becomes a normal tab once edited or opened for good.

import type { DocumentInfo, TextFormat } from "@devforge/editor";

export interface Tab {
  key: string;
  /** The open document; each tab holds one open of it. */
  document: DocumentInfo;
  preview: boolean;
  /** The size of a file that is not text; the core has no document of it. */
  binary?: number;
}

/** Whether `tab` shows what the page reads itself, a picture or a binary file: the core has no document of it. */
export const isPictureTab = (tab: Tab) => tab.document.id < 0;

export interface Group {
  id: string;
  tabs: Tab[];
  active: string | null;
}

export type Direction = "row" | "column";

export type Node =
  | { kind: "group"; id: string }
  | { kind: "split"; id: string; direction: Direction; ratio: number; first: Node; second: Node };

export interface EditorLayout {
  groups: Record<string, Group>;
  root: Node;
  activeGroup: string;
}

/** A change and the tabs it took off screen, whose documents the caller closes. */
export interface Outcome {
  layout: EditorLayout;
  closed: Tab[];
}

/** Smallest share of a split either side keeps. */
export const MIN_RATIO = 0.1;

export function initial(groupId: string): EditorLayout {
  return { groups: { [groupId]: { id: groupId, tabs: [], active: null } }, root: { kind: "group", id: groupId }, activeGroup: groupId };
}

function withGroup(layout: EditorLayout, group: Group): EditorLayout {
  return { ...layout, groups: { ...layout.groups, [group.id]: group } };
}

export function activeTab(layout: EditorLayout, groupId = layout.activeGroup): Tab | undefined {
  const group = layout.groups[groupId];
  return group?.tabs.find((tab) => tab.key === group.active);
}

/**
 * Shows `tab`'s document in the active group. A tab already showing the same file is reused
 * (and kept for good unless this is a preview); a preview replaces the group's preview tab.
 */
export function open(layout: EditorLayout, tab: Tab): Outcome {
  const group = layout.groups[layout.activeGroup];
  if (!group) return { layout, closed: [tab] };
  const existing = group.tabs.find((t) => t.document.path === tab.document.path);
  if (existing) {
    const tabs = tab.preview ? group.tabs : group.tabs.map((t) => (t === existing ? { ...t, preview: false } : t));
    return { layout: withGroup(layout, { ...group, tabs, active: existing.key }), closed: [tab] };
  }
  const preview = tab.preview ? group.tabs.find((t) => t.preview) : undefined;
  if (preview) {
    const tabs = group.tabs.map((t) => (t === preview ? tab : t));
    return { layout: withGroup(layout, { ...group, tabs, active: tab.key }), closed: [preview] };
  }
  const at = group.tabs.findIndex((t) => t.key === group.active);
  const tabs = [...group.tabs];
  tabs.splice(at + 1, 0, tab);
  return { layout: withGroup(layout, { ...group, tabs, active: tab.key }), closed: [] };
}

export function activate(layout: EditorLayout, groupId: string, key: string): EditorLayout {
  const group = layout.groups[groupId];
  if (!group || !group.tabs.some((t) => t.key === key)) return layout;
  return { ...withGroup(layout, { ...group, active: key }), activeGroup: groupId };
}

export function focusGroup(layout: EditorLayout, groupId: string): EditorLayout {
  return layout.groups[groupId] ? { ...layout, activeGroup: groupId } : layout;
}

/** Keeps a preview tab for good. */
export function pin(layout: EditorLayout, groupId: string, key: string): EditorLayout {
  const group = layout.groups[groupId];
  if (!group) return layout;
  return withGroup(layout, { ...group, tabs: group.tabs.map((t) => (t.key === key ? { ...t, preview: false } : t)) });
}

/** Keeps every preview tab of `documentId` for good, e.g. once it is edited. */
export function pinDocument(layout: EditorLayout, documentId: number): EditorLayout {
  let next = layout;
  for (const group of Object.values(layout.groups)) {
    for (const tab of group.tabs) {
      if (tab.preview && tab.document.id === documentId) next = pin(next, group.id, tab.key);
    }
  }
  return next;
}

/** `layout` with the tabs of document `documentId` showing its file at `path`, named `name`. */
export function relocateDocument(layout: EditorLayout, documentId: number, path: string, name: string): EditorLayout {
  let changed = false;
  const groups = Object.fromEntries(
    Object.entries(layout.groups).map(([id, group]) => {
      if (!group.tabs.some((tab) => tab.document.id === documentId)) return [id, group];
      changed = true;
      const tabs = group.tabs.map((tab) => (tab.document.id === documentId ? { ...tab, document: { ...tab.document, path, name } } : tab));
      return [id, { ...group, tabs }];
    }),
  );
  return changed ? { ...layout, groups } : layout;
}

/** `layout` with document `documentId` stored as `format`. */
export function reformatDocument(layout: EditorLayout, documentId: number, format: TextFormat, lossy: boolean): EditorLayout {
  const groups = Object.fromEntries(
    Object.entries(layout.groups).map(([id, group]) => {
      if (!group.tabs.some((tab) => tab.document.id === documentId)) return [id, group];
      const tabs = group.tabs.map((tab) => (tab.document.id === documentId ? { ...tab, document: { ...tab.document, format, lossy } } : tab));
      return [id, { ...group, tabs }];
    }),
  );
  return { ...layout, groups };
}

/** Removes the group `id` from the tree, its sibling taking the parent's place. */
function prune(node: Node, id: string): Node | null {
  if (node.kind === "group") return node.id === id ? null : node;
  const first = prune(node.first, id);
  const second = prune(node.second, id);
  if (!first) return second;
  if (!second) return first;
  return first === node.first && second === node.second ? node : { ...node, first, second };
}

function firstGroup(node: Node): string {
  return node.kind === "group" ? node.id : firstGroup(node.first);
}

/** Closes a tab; an emptied group goes away unless it is the last one. */
export function close(layout: EditorLayout, groupId: string, key: string): Outcome {
  const group = layout.groups[groupId];
  const index = group?.tabs.findIndex((t) => t.key === key) ?? -1;
  if (!group || index < 0) return { layout, closed: [] };
  const closed = group.tabs[index] as Tab;
  const tabs = group.tabs.filter((t) => t.key !== key);
  if (tabs.length === 0 && Object.keys(layout.groups).length > 1) {
    const root = prune(layout.root, groupId) ?? layout.root;
    const groups = { ...layout.groups };
    delete groups[groupId];
    const activeGroup = layout.activeGroup === groupId ? firstGroup(root) : layout.activeGroup;
    return { layout: { groups, root, activeGroup }, closed: [closed] };
  }
  // The neighbour to the right takes over, else the one to the left.
  const active = group.active === key ? (tabs[index] ?? tabs[index - 1] ?? null)?.key ?? null : group.active;
  return { layout: withGroup(layout, { ...group, tabs, active }), closed: [closed] };
}

function replaceNode(node: Node, id: string, replacement: Node): Node {
  if (node.kind === "group") return node.id === id ? replacement : node;
  const first = replaceNode(node.first, id, replacement);
  const second = replaceNode(node.second, id, replacement);
  return first === node.first && second === node.second ? node : { ...node, first, second };
}

/**
 * Splits group `groupId`, the new group (showing `tab`) after it or `before` it, and makes it
 * active.
 */
export function split(
  layout: EditorLayout,
  groupId: string,
  direction: Direction,
  ids: { group: string; split: string },
  tab: Tab,
  before = false,
): EditorLayout {
  if (!layout.groups[groupId]) return layout;
  const old: Node = { kind: "group", id: groupId };
  const added: Node = { kind: "group", id: ids.group };
  const node: Node = {
    kind: "split",
    id: ids.split,
    direction,
    ratio: 0.5,
    first: before ? added : old,
    second: before ? old : added,
  };
  return {
    groups: { ...layout.groups, [ids.group]: { id: ids.group, tabs: [tab], active: tab.key } },
    root: replaceNode(layout.root, groupId, node),
    activeGroup: ids.group,
  };
}

/**
 * Moves tab `key` of group `from` before the tab now at `index` of group `to` (its end when
 * there is none), and shows it. A group that shows the same file already keeps its own tab,
 * and a group left empty goes away.
 */
export function moveTab(layout: EditorLayout, from: string, key: string, to: string, index: number): Outcome {
  const tab = layout.groups[from]?.tabs.find((t) => t.key === key);
  const target = layout.groups[to];
  if (!tab || !target) return { layout, closed: [] };
  if (from === to) {
    const at = target.tabs.indexOf(tab);
    const tabs = target.tabs.filter((t) => t !== tab);
    tabs.splice(at < index ? index - 1 : index, 0, tab);
    return { layout: activate(withGroup(layout, { ...target, tabs }), to, key), closed: [] };
  }
  const left = close(layout, from, key).layout;
  const same = target.tabs.find((t) => t.document.path === tab.document.path);
  if (same) return { layout: activate(left, to, same.key), closed: [tab] };
  const tabs = [...target.tabs];
  tabs.splice(index, 0, { ...tab, preview: false });
  return { layout: activate(withGroup(left, { ...target, tabs }), to, key), closed: [] };
}

export type Side = "left" | "right" | "top" | "bottom";

/** Moves tab `key` of group `from` into a new group on `side` of group `to`. */
export function moveToSide(
  layout: EditorLayout,
  from: string,
  key: string,
  to: string,
  side: Side,
  ids: { group: string; split: string },
): EditorLayout {
  const group = layout.groups[from];
  const tab = group?.tabs.find((t) => t.key === key);
  // A group's only tab beside itself is where it is.
  if (!group || !tab || !layout.groups[to] || (from === to && group.tabs.length === 1)) return layout;
  const left = close(layout, from, key).layout;
  const direction = side === "left" || side === "right" ? "row" : "column";
  return split(left, to, direction, ids, { ...tab, preview: false }, side === "left" || side === "top");
}

/** The side of a box a point at `x`, `y` (shares of its width and height) is near; null in its middle. */
export function sideAt(x: number, y: number): Side | null {
  const near: [number, Side][] = [
    [x, "left"],
    [1 - x, "right"],
    [y, "top"],
    [1 - y, "bottom"],
  ];
  const [share, side] = near.reduce((best, one) => (one[0] < best[0] ? one : best));
  return share < 0.25 ? side : null;
}

/** Sets the share of the first child of split `id`. */
export function setRatio(layout: EditorLayout, id: string, ratio: number): EditorLayout {
  const clamped = Math.min(1 - MIN_RATIO, Math.max(MIN_RATIO, ratio));
  const update = (node: Node): Node => {
    if (node.kind === "group") return node;
    if (node.id === id) return { ...node, ratio: clamped };
    const first = update(node.first);
    const second = update(node.second);
    return first === node.first && second === node.second ? node : { ...node, first, second };
  };
  return { ...layout, root: update(layout.root) };
}

/** Every tab on screen, for closing their documents. */
export function allTabs(layout: EditorLayout): Tab[] {
  return Object.values(layout.groups).flatMap((group) => group.tabs);
}

// --- Sessions: the layout kept between runs (hot_exit.rs), by file path ---

export interface SavedTab {
  path: string;
  preview: boolean;
}

export interface SavedGroup {
  tabs: SavedTab[];
  /** Index of the active tab, if any. */
  active: number | null;
}

export type SavedNode =
  | { kind: "group"; group: number }
  | { kind: "split"; direction: Direction; ratio: number; first: SavedNode; second: SavedNode };

export interface SavedLayout {
  version: 1;
  groups: SavedGroup[];
  root: SavedNode;
  activeGroup: number;
}

/** The layout as kept between runs. */
export function toSaved(layout: EditorLayout): SavedLayout {
  const order: string[] = [];
  const node = (n: Node): SavedNode => {
    if (n.kind === "group") {
      order.push(n.id);
      return { kind: "group", group: order.length - 1 };
    }
    return { kind: "split", direction: n.direction, ratio: n.ratio, first: node(n.first), second: node(n.second) };
  };
  const root = node(layout.root);
  const groups = order.map((id): SavedGroup => {
    const group = layout.groups[id] ?? { id, tabs: [], active: null };
    const active = group.tabs.findIndex((tab) => tab.key === group.active);
    return {
      tabs: group.tabs.map((tab) => ({ path: tab.document.path, preview: tab.preview })),
      active: active < 0 ? null : active,
    };
  });
  return { version: 1, groups, root, activeGroup: Math.max(0, order.indexOf(layout.activeGroup)) };
}

/** Whether `value` is a layout [`toSaved`] wrote. */
export function isSaved(value: unknown): value is SavedLayout {
  const saved = value as SavedLayout | null;
  return typeof saved === "object" && saved !== null && saved.version === 1 && Array.isArray(saved.groups) && typeof saved.root === "object";
}

/**
 * The layout `saved` describes, with `tabs[i]` the tabs that could be opened again for group
 * `i` (files that are gone are left out). Groups left without tabs go away, unless none is
 * left; `ids` names the new groups and splits.
 */
export function fromSaved(saved: SavedLayout, tabs: Tab[][], ids: () => string): EditorLayout {
  const groups: Record<string, Group> = {};
  const groupIds = new Map<number, string>();
  saved.groups.forEach((group, index) => {
    const opened = tabs[index] ?? [];
    if (opened.length === 0) return;
    const id = ids();
    groupIds.set(index, id);
    // The active tab is the saved one if it opened, else the first.
    const wanted = group.active === null ? undefined : group.tabs[group.active]?.path;
    const active = opened.find((tab) => tab.document.path === wanted) ?? opened[0];
    groups[id] = { id, tabs: opened, active: active?.key ?? null };
  });
  const node = (n: SavedNode): Node | null => {
    if (n.kind === "group") {
      const id = groupIds.get(n.group);
      return id ? { kind: "group", id } : null;
    }
    const first = node(n.first);
    const second = node(n.second);
    if (!first) return second;
    if (!second) return first;
    const ratio = Math.min(1 - MIN_RATIO, Math.max(MIN_RATIO, n.ratio));
    return { kind: "split", id: ids(), direction: n.direction === "column" ? "column" : "row", ratio, first, second };
  };
  const root = node(saved.root);
  if (!root) return initial(ids());
  const activeGroup = groupIds.get(saved.activeGroup) ?? firstGroup(root);
  return { groups, root, activeGroup };
}

/** Which tabs of a group a "close others / to the right / all" asks to close, from tab `key`. */
export function tabsToClose(group: Group, key: string, which: "others" | "right" | "all"): string[] {
  const keys = group.tabs.map((tab) => tab.key);
  const at = keys.indexOf(key);
  switch (which) {
    case "others":
      return at < 0 ? [] : keys.filter((k) => k !== key);
    case "right":
      return at < 0 ? [] : keys.slice(at + 1);
    case "all":
      return keys;
  }
}
