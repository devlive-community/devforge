// Declarative views as the core serves them (crates/app/devforge-desktop/src/views.rs). Texts
// are translation keys of the plugin; item fields are the plugin's data.

export type Item = Record<string, unknown>;

export interface ItemTemplate {
  text: string;
  description?: string | null;
  icon?: string | null;
  /** The fields with a file's size in bytes and when it changed (milliseconds since 1970). */
  size?: string | null;
  modified?: string | null;
}

export interface ColumnSpec {
  field: string;
  title: string;
  width?: number | null;
}

export type Source = { provider: string } | { items: Item[] };

export interface Invoke {
  command: string;
}

export type ToolbarItem = { action: string } | { separator: boolean };

export type ViewNode =
  | { type: "column"; children: ViewNode[] }
  | { type: "row"; children: ViewNode[] }
  | { type: "tabs"; tabs: { title: string; content: ViewNode }[] }
  | { type: "toolbar"; items: ToolbarItem[] }
  | { type: "search"; target: string; placeholder?: string | null }
  | { type: "list"; id: string; source: Source; item: ItemTemplate; onSelect?: Invoke | null; onActivate?: Invoke | null; contextMenu?: string | null; empty?: string | null }
  | { type: "tree"; id: string; source: Source; item: ItemTemplate; onSelect?: Invoke | null; onActivate?: Invoke | null; onDrop?: Invoke | null; multiple?: boolean; keys?: Record<string, Invoke>; contextMenu?: string | null; reveal?: string | null; create?: string | null; options?: string[]; empty?: string | null }
  | { type: "table"; id: string; source: Source; columns: ColumnSpec[]; onSelect?: Invoke | null; onActivate?: Invoke | null; contextMenu?: string | null; empty?: string | null }
  | { type: "empty"; title: string; description?: string | null; icon?: string | null; action?: string | null }
  | { type: "markdown"; text: string }
  | { type: "progress"; value?: number | null; label?: string | null };

export interface Page {
  items: Item[];
  total: number;
}

/** What a view needs from its host. */
export interface ViewHost {
  /** One page of collection `node`; `parent` is a tree item's id. */
  page(node: string, parent: string | null, query: string, offset: number, limit: number): Promise<Page>;
  /** Runs a plugin command with the item it was chosen on. */
  invoke(command: string, item: Item): void;
  /** Runs a plugin command with all the items selected, `item` the one the focus is on; optional. */
  invokeAll?(command: string, item: Item, items: Item[]): void;
  /** Opens the context menu `menu` (a menu group) for `item`, one of the selected `items`, at a point; optional. */
  contextMenu?(menu: string, item: Item, at: { x: number; y: number }, items: Item[]): void;
  /** Runs `command` for `items` dragged onto `target`; optional. */
  drop?(command: string, items: Item[], target: Item): void;
  /**
   * The token classes that color the name of the file at `path` by the marks plugins put on
   * files (its state in version control); optional. Trees whose items name files (`reveal`)
   * use it.
   */
  fileClass?(path: string): string;
  /** What a tree says after a file's name: its size in bytes and when it changed. Optional. */
  fileDetails?(size: number | null, modified: number | null): string;
  /**
   * Where the file at `path` is in a tree of files when it is not among its first items (one of
   * a library): the ids of the items to open, and the path its own item has below them; the last
   * of those opened is its place when that is null. Null when the tree does not have it. Optional.
   */
  place?(path: string): Promise<{ open: string[]; path: string | null } | null>;
  /** Calls `listener` whenever those marks change; returns a stop. Optional. */
  onFileMarks?(listener: () => void): () => void;
  /**
   * What collection `node` of the view last kept for the window's project (a tree's open
   * folders and selected item), or `null`; optional. With `saveState`, the view looks as it
   * was left when the project opens again.
   */
  state?(node: string): Promise<unknown>;
  /** Keeps `state` for collection `node`; optional. */
  saveState?(node: string, state: unknown): void;
  /** Runs a plugin action from a toolbar. */
  runAction(action: string): void;
  /** The translated text of a plugin action. */
  actionText(action: string): string;
  /** Translates a key of the plugin. */
  text(key: string, values?: Record<string, unknown>): string;
  /** Texts of the host itself (loading, errors). */
  hostText: { loading: string; failed: (reason: unknown) => string; retry: string; expand: string; collapse: string };
}

/** A field of an item as text. */
export function field(item: Item, name: string | null | undefined): string {
  if (!name) return "";
  const value = item[name];
  if (value === null || value === undefined) return "";
  return typeof value === "object" ? JSON.stringify(value) : String(value);
}
