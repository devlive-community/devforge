// Renaming and moving a file through its language, so the code that names what it declares
// follows (the class of a Java file and its uses). The file is opened in the core for the
// question and closed before the change set applies, so its changes are written to disk.

import type { DfpClient } from "@devforge/protocol";
import type { OutlineNode } from "@devforge/editor";
import { toast } from "@devforge/ui";

import { core } from "../dfp.ts";
import { askMove } from "../editor/MoveDialog.tsx";
import type { MoveSubject } from "../editor/MoveDialog.tsx";
import i18n, { loadNamespaces, pluginText } from "../i18n.ts";
import { refactor, type ChangeSet } from "../refactor/store.ts";

interface Opened {
  id: number;
  version: number;
  text: string;
}

type Problem = { problem: string; plugin: string | null };
type Answer = { changeSet: ChangeSet; plugin: string | null } | Problem | null;

/** How a change is made: comments and strings too, and shown before it is applied. */
export interface How {
  mentions?: boolean;
  preview?: boolean;
}

/** What happened: done through the language, or left to a plain file operation. */
export type Outcome = "done" | "cancelled" | "plain";

const stemOf = (name: string) => (name.lastIndexOf(".") > 0 ? name.slice(0, name.lastIndexOf(".")) : name);
const extensionOf = (name: string) => (name.lastIndexOf(".") > 0 ? name.slice(name.lastIndexOf(".")) : "");

async function say(client: DfpClient, answer: Problem): Promise<void> {
  if (answer.plugin) await loadNamespaces(client, [answer.plugin]);
  const text = answer.plugin ? pluginText(answer.plugin, answer.problem) : i18n.t(answer.problem as never);
  toast({ title: text, tone: "warning" });
}

/** Opens `path` in the core, asks `ask`, and closes it again before returning. */
async function asking<T>(client: DfpClient, path: string, ask: (document: Opened) => Promise<T>): Promise<T> {
  const document = await client.request<Opened>("document/open", { path });
  try {
    return await ask(document);
  } finally {
    await client.request("document/close", { id: document.id }).catch(() => undefined);
  }
}

/**
 * Renames the file at `path` to `name` by renaming what it is named after (a Java file's
 * class), when its language can: `plain` when it cannot, or the file is not named after
 * anything.
 */
export async function renameThroughLanguage(path: string, name: string, { mentions = false, preview = false }: How = {}): Promise<Outcome> {
  const client = await core();
  const old = path.split(/[\\/]/).pop() ?? path;
  if (!client || extensionOf(old) !== extensionOf(name) || stemOf(old) === stemOf(name)) return "plain";
  const stem = stemOf(old);
  const answer = await asking<Answer | "plain">(client, path, async (document) => {
    const info = await client.request<{ rename?: boolean }>("language/info", { id: document.id });
    if (!info.rename) return "plain";
    const structure = await client.request<{ outline: OutlineNode[] }>("structure/get", { id: document.id });
    const node = structure.outline.find((n) => n.name === stem);
    if (!node) return "plain";
    const offset = document.text.indexOf(stem, node.from);
    if (offset < 0 || offset >= node.to) return "plain";
    const at = { id: document.id, version: document.version, offset };
    const prepared = await client.request<{ name?: string } | null>("language/prepareRename", at);
    if (prepared?.name !== stem) return "plain";
    return client.request<Answer>("language/rename", { ...at, newName: stemOf(name), textOccurrences: mentions });
  });
  if (answer === "plain" || answer === null) return "plain";
  if ("problem" in answer) {
    await say(client, answer);
    return "cancelled";
  }
  await refactor(answer.changeSet, answer.plugin, preview);
  return "done";
}

/**
 * Makes the file or folder at `path` into `to`, the code and configurations that name it or
 * what is in it changed with it (a package's imports, the paths other files import it by).
 * `plain` when nothing names it.
 */
export async function moveWithCode(path: string, to: string, { mentions = false, preview = false }: How = {}): Promise<Outcome> {
  const client = await core();
  if (!client) return "plain";
  const answer = await client.request<Answer>("language/moveFiles", { path, to, mentions });
  if (answer === null) return "plain";
  if ("problem" in answer) {
    await say(client, answer);
    return "cancelled";
  }
  if (answer.plugin) await loadNamespaces(client, [answer.plugin]);
  await refactor(answer.changeSet, answer.plugin, preview);
  return "done";
}

/**
 * Moves the file at `path` through its language: to `folder` when given, else where the user
 * chooses in the move dialog. `plain` when its language cannot move it.
 */
export async function moveThroughLanguage(path: string, folder?: string): Promise<Outcome> {
  const client = await core();
  if (!client) return "plain";
  const answer = await asking<Answer | "plain" | "cancelled">(client, path, async (document) => {
    // The start of the file: the file's classes rather than a name in it.
    const at = { id: document.id, version: document.version, offset: 0 };
    const subject = await client.request<((MoveSubject & { plugin: string | null }) | Problem) | null>("language/prepareMove", at);
    if (!subject || "problem" in subject) return "plain";
    if (folder !== undefined) return client.request<Answer>("language/move", { ...at, folder });
    if (subject.plugin) await loadNamespaces(client, [subject.plugin]);
    const choice = await askMove(subject);
    if (!choice) return "cancelled";
    const answer = await client.request<Answer>("language/move", { ...at, target: choice.target });
    return answer && !("problem" in answer) && choice.preview ? { ...answer, preview: true } : answer;
  });
  if (answer === "plain" || answer === null) return "plain";
  if (answer === "cancelled") return "cancelled";
  if ("problem" in answer) {
    await say(client, answer);
    return "cancelled";
  }
  await refactor(answer.changeSet, answer.plugin, "preview" in answer);
  return "done";
}
