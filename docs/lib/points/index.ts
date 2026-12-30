import type { Text } from "../fields";
import { ai } from "./ai";
import { languages } from "./languages";
import { running } from "./running";
import type { Points } from "./types";
import { workbench } from "./workbench";

/** The points of the platform, by what they are for; each by the last part of its id. */
export const groups: readonly { title: Text; points: Points }[] = [
  { title: ["Windows, menus, looks, and files", "窗口、菜单、外观与文件"], points: workbench },
  { title: ["Languages and the editor", "语言与编辑器"], points: languages },
  { title: ["Running, debugging, and projects", "运行、调试与项目"], points: running },
  { title: ["AI and the Agent", "AI 与 Agent"], points: ai },
];
