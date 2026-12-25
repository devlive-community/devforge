// The workbench as the core describes it (crates/app/devforge-desktop/src/workbench.rs).

export type Anchor = "left" | "right" | "bottom";

export interface ToolWindow {
  /** `<plugin id>.<name>`. */
  id: string;
  plugin: string;
  /** Translation key in the plugin's messages. */
  title: string;
  icon: string | null;
  anchor: Anchor;
  /** Whether a declarative view fills it. */
  hasView: boolean;
  /** A UI module of the plugin that fills it, under its `ui/` folder. */
  module: string | null;
  /** An HTML page of the plugin shown in a sandboxed frame, under its `ui/` folder. */
  webview: string | null;
  /** The plugin's version. */
  version: string;
  /** A view of the platform's own that fills it, such as `run`. */
  builtin?: string | null;
  /** Lower comes first on its side's stripe. */
  order?: number;
  /** Whether it has a button on its stripe unless the user chooses otherwise. */
  button?: boolean;
}

export interface StatusBarWidget {
  id: string;
  plugin: string;
  alignment: "left" | "right";
  text: string;
  tooltip: string | null;
  order: number;
  /** A UI module of the plugin that draws it, under its `ui/` folder. */
  module?: string | null;
  /** The plugin's version. */
  version?: string;
}

export interface Panel {
  open: string | null;
  size: number;
}

export type Layout = Record<Anchor, Panel>;

export interface WorkbenchState {
  toolWindows: ToolWindow[];
  statusBarWidgets: StatusBarWidget[];
  layout: Layout;
}
