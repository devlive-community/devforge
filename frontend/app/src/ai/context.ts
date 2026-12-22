// What a question or a task mentions: for the core and the plugins to resolve, and the pieces
// only the page has (`@selection`, `@run`).

import { toast } from "@devforge/ui";
import i18next from "i18next";

import { activeTab } from "../editor/layout.ts";
import { activeCommands, useEditor } from "../editor/store.ts";
import { describeRun } from "../run/describe.ts";
import { useRun } from "../run/store.ts";
import { workspace } from "./host.ts";
import { mentionsOf, type Mention } from "./model.ts";

/** A mention there is (`ai/mentions`). */
export interface MentionKind {
  mention: string;
  title: string;
  plugin?: string;
  client: boolean;
  argument?: string;
  network: boolean;
}

export interface QuestionContext {
  mentions: Mention[];
  items: Record<string, unknown>[];
}

/** The active editor's selection as a piece of context, if there is one. */
function selectionItem(): Record<string, unknown> | null {
  const tab = activeTab(useEditor.getState().layout);
  const selection = activeCommands()?.selection();
  const path = tab?.document.path;
  if (!selection || !path) return null;
  const root = workspace();
  const relative = root && path.startsWith(root) ? path.slice(root.length).replace(/^[\\/]+/, "") : path;
  return {
    kind: "selection",
    title: relative,
    text: selection.text,
    origin: { path: relative, lines: [selection.from + 1, selection.to + 1] },
    priority: "focus",
  };
}

/** The execution the console shows, else the last one. */
function runItem(): Record<string, unknown> {
  const { executions, shown, outputs, tests } = useRun.getState();
  const execution = executions.find((e) => e.id === shown) ?? executions[executions.length - 1];
  return {
    kind: "run",
    title: execution?.name ?? "run",
    text: execution ? describeRun(execution, outputs[execution.id], tests[execution.id]) : "(nothing has been run)",
    priority: "mentioned",
  };
}

/**
 * What `text` mentions among `kinds`; null, having said why, when it asks about a selection
 * and there is none.
 */
export function contextOf(text: string, kinds: readonly MentionKind[]): QuestionContext | null {
  const items: Record<string, unknown>[] = [];
  const own = mentionsOf(text, kinds.filter((kind) => kind.client).map((kind) => kind.mention)).map((m) => m.mention);
  if (own.includes("selection")) {
    const selection = selectionItem();
    if (!selection) {
      toast({ title: i18next.t("ai.chat.nothingSelected"), tone: "warning" });
      return null;
    }
    items.push(selection);
  }
  if (own.includes("run")) items.push(runItem());
  return { mentions: mentionsOf(text, kinds.filter((kind) => !kind.client).map((kind) => kind.mention)), items };
}
