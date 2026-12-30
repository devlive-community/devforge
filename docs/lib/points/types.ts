import type { Source, Text } from "../fields";

/** A method the platform calls in the plugin's code. */
export interface Method {
  name: string;
  /** What it is given. */
  given?: string;
  /** What it answers. */
  answers?: string;
  does: Text;
}

/** What the reference says about an extension point. */
export interface PointText {
  /** What a plugin adds with it, and where users see that. */
  does: Text;
  /** The structures its entries are read into. */
  sources: readonly Source[];
  /** What each field does, by its name in the manifest. */
  fields: Readonly<Record<string, Text>>;
  /** Fields the point reads that are in none of the structures. */
  more?: readonly { name: string; type: Text; required: boolean }[];
  /** The methods of the code that `impl` names. */
  methods?: readonly Method[];
  /** What else to know, below the tables. */
  notes?: readonly Text[];
  /** An example, where the sources have none. */
  example?: string;
}

export type Points = Readonly<Record<string, PointText>>;

export const desktop = (file: string, struct: string, more: Partial<Source> = {}): Source => ({
  file: `crates/app/devforge-desktop/src/${file}.rs`,
  struct,
  ...more,
});

export const id: Text = ["Names the entry; unique among the plugin’s entries of this point. Keep it from version to version.", "条目的标识，在本插件对该扩展点的贡献中不能重复。升级版本时请保持不变。"];
export const impl: Text = [
  "The name the platform calls the plugin’s code by. The code gets it with each call, so one program can answer for several entries.",
  "平台调用插件代码时使用的实现名称。每次调用都会带上它，因此一个程序可以负责多个条目。",
];
export const title: Text = ["The name users see: a key of the plugin’s `locales/en.json`.", "用户看到的名称，写插件 `locales/en.json` 中的键。"];
export const extensions: Text = [
  "Ends of the names of the files it is for, with the dot: `[\".toy\"]`. The longest one that fits decides.",
  "适用文件的后缀，要带点，如 `[\".toy\"]`。多个都符合时以最长的为准。",
];
export const filenames: Text = ["Whole names of files it is for, such as `[\"Dockerfile\"]`. They go before `extensions`.", "适用文件的完整文件名，如 `[\"Dockerfile\"]`，优先于 `extensions`。"];
export const within: Text = [
  "Only files in one place of a project: `{ beside = \"Chart.yaml\", folder = \"templates\" }` takes those below the folder `templates` that stands beside a `Chart.yaml`.",
  "只适用于项目中某个位置的文件：`{ beside = \"Chart.yaml\", folder = \"templates\" }` 表示与 `Chart.yaml` 同级的 `templates` 文件夹下的文件。",
];
export const module: Text = [
  "The UI module that draws it: a path below the plugin’s `ui/` folder. Needs the permission `ui = [\"ui-module\"]`.",
  "绘制界面的 UI 模块，路径在插件的 `ui/` 文件夹下。需要权限 `ui = [\"ui-module\"]`。",
];
export const order: Text = ["Where it stands among the others: lower comes first. 0 when left out.", "排列位置，数字小的在前。省略时为 0。"];
