// AI edits from the editor: the answer replaces a range and is shown as a one-file change set.

import { toast, toasts } from "@devforge/ui";
import { RequestFailed } from "@devforge/protocol";
import i18next from "i18next";

import { errorText } from "../errors.ts";
import { previewRefactoring } from "../refactor/store.ts";
import { useWorkbench } from "../workbench/store.ts";
import { openSession, startTask, useAgent } from "./agentStore.ts";
import { ask, call, workspace } from "./store.ts";

const encoder = new TextEncoder();

/** The UTF-8 length of `text`, as the core counts offsets. */
export function byteLength(text: string): number {
  return encoder.encode(text).length;
}

/** `path` relative to the workspace, as the model and the log see it. */
export function relativePath(path: string): string {
  const root = workspace();
  return root && path.startsWith(root) ? path.slice(root.length).replace(/^[\\/]+/, "") : path;
}

let next = 0;

/**
 * Asks the edit role to do `instruction` to `[from, to)` of `text` (UTF-16 offsets), then
 * shows the result to accept.
 */
export async function rewrite(path: string, text: string, from: number, to: number, instruction: string): Promise<void> {
  const id = `edit-${++next}`;
  const start = byteLength(text.slice(0, from));
  const end = start + byteLength(text.slice(from, to));
  const working = toast({
    title: i18next.t("ai.edit.working"),
    duration: 0,
    action: { label: i18next.t("ai.chat.stop"), onClick: () => void call("aiEdit/cancel", { id }) },
  });
  try {
    const answer = await call<{ start: number; end: number; text: string }>("aiEdit/rewrite", {
      id,
      workspace: workspace(),
      path: relativePath(path),
      text,
      start,
      end,
      instruction,
    });
    if (answer.text === text.slice(from, to)) {
      toast({ title: i18next.t("ai.edit.unchanged") });
      return;
    }
    await previewRefactoring({
      title: "ai.edit.changeTitle",
      changes: [{ path, kind: "edit", edits: [{ start: answer.start, end: answer.end, text: answer.text, old: text.slice(from, to) }] }],
    }, null, "change");
  } catch (reason) {
    const cancelled = reason instanceof RequestFailed && reason.error.code === "cancelled";
    if (!cancelled) toast({ title: errorText(reason), tone: "danger" });
  } finally {
    toasts.dismiss(working);
  }
}

/** Shows the chat and asks it to explain the selection. */
export async function explainSelection(): Promise<void> {
  const { toolWindows, layout, setLayout } = useWorkbench.getState();
  const window = toolWindows.find((w) => w.builtin === "aiChat");
  if (window && layout[window.anchor].open !== window.id) {
    setLayout({ ...layout, [window.anchor]: { ...layout[window.anchor], open: window.id } });
  }
  await ask(i18next.t("ai.edit.explainQuestion"));
}

/**
 * Has the agent write tests for the file at `path`, or for its lines `first`..`last` (from 1),
 * where the project keeps its tests, in a session of its own and in edit mode, or auto when
 * that is the one chosen; a plugin for the language may give it what
 * it needs to run them and fix them until they pass.
 */
export async function generateTests(path: string, lines?: { first: number; last: number }): Promise<void> {
  const { toolWindows, layout, setLayout } = useWorkbench.getState();
  const window = toolWindows.find((w) => w.builtin === "aiAgent");
  if (window && layout[window.anchor].open !== window.id) {
    setLayout({ ...layout, [window.anchor]: { ...layout[window.anchor], open: window.id } });
  }
  const file = `@file:${relativePath(path)}${lines ? `:${lines.first}-${lines.last}` : ""}`;
  const { mode } = useAgent.getState();
  await openSession(null);
  await startTask(i18next.t("ai.edit.testsTask", { file }), mode === "auto" ? "auto" : "edit");
}
