// The project view's file actions (crates/app/devforge-desktop/src/files.rs): the core tells
// the window `files/command {command, args: {item}}`; this asks for a name or a confirmation,
// then calls `files/*`.

import { isWithin } from "@devforge/plugin-ui";
import { Button, Checkbox, ConfirmDialog, Input, Modal, toast } from "@devforge/ui";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { create } from "zustand";

import { boot } from "../boot.ts";
import { core } from "../dfp.ts";
import { openFile } from "../editor/store.ts";
import { errorText } from "../errors.ts";
import { openSettings } from "../settings/store.ts";
import { refactor } from "../refactor/store.ts";
import { moveThroughLanguage, moveWithCode, renameThroughLanguage, type How, type Outcome } from "./languageOps.ts";

/** A file or folder of the project view, as its items carry it. */
interface FileItem {
  path: string;
  name?: string;
  kind?: "dir" | "file";
}

type Asked =
  | { kind: "create"; folder: string; dir: boolean }
  | { kind: "rename"; item: FileItem }
  | { kind: "move"; item: FileItem }
  | { kind: "template"; folder: string; template: string; file: string }
  | { kind: "delete"; items: FileItem[] };

const useDialogs = create<{ asked: Asked | null; busy: boolean }>()(() => ({ asked: null, busy: false }));

const nameOf = (path: string) => path.split(/[\\/]/).pop() ?? path;
const folderOf = (path: string) => path.slice(0, Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\")));

async function call<T>(method: string, params: unknown): Promise<T | undefined> {
  const client = await core();
  if (!client) return undefined;
  try {
    return await client.request<T>(method, params);
  } catch (reason) {
    toast({ title: errorText(reason), tone: "danger" });
    return undefined;
  }
}

/** What `change` came to, a failure told and taken as an end of it. */
const told = (change: Promise<Outcome>): Promise<Outcome> =>
  change.catch((reason: unknown) => {
    toast({ title: errorText(reason), tone: "danger" });
    return "cancelled" as const;
  });

/**
 * Moves files dragged onto the folder `target`: each file its language can move (a Java
 * class) through the move refactoring, the others with the code that names them.
 */
async function dropInto(items: FileItem[], target: FileItem): Promise<void> {
  if (target.kind !== "dir") return;
  const plain: string[] = [];
  for (const item of items) {
    if (folderOf(item.path) === target.path) continue;
    // Into itself it cannot go: moving it says so.
    if (isWithin(target.path, item.path)) {
      plain.push(item.path);
      continue;
    }
    let outcome = item.kind === "dir" ? "plain" : await told(moveThroughLanguage(item.path, target.path));
    if (outcome === "plain") outcome = await told(moveWithCode(item.path, `${target.path}/${nameOf(item.path)}`));
    if (outcome === "plain") plain.push(item.path);
  }
  if (plain.length > 0) await call("files/move", { paths: plain, folder: target.path });
}

/** `items` without those inside a folder that is one of them too. */
const outermost = (items: FileItem[]) => items.filter((item) => !items.some((other) => other !== item && isWithin(item.path, other.path)));

/** What was last copied or cut in the project view, for pasting. */
let kept: { items: FileItem[]; cut: boolean } | null = null;

function keep(items: FileItem[], cut: boolean): void {
  kept = { items, cut };
  // Pasted into text, they are their paths.
  void navigator.clipboard?.writeText(items.map((item) => item.path).join("\n")).catch(() => undefined);
}

/** Puts what was copied or cut into the folder `at` is or is in. */
async function paste(at: FileItem): Promise<void> {
  if (!kept) return;
  const { items, cut } = kept;
  // A folder pasted onto itself goes beside itself.
  const into = at.kind === "dir" && !items.some((item) => item.path === at.path) ? at.path : folderOf(at.path);
  if (cut) {
    kept = null;
    await dropInto(items, { path: into, kind: "dir" });
    return;
  }
  const done = await call<{ paths: string[] }>("files/copy", { paths: items.map((item) => item.path), folder: into });
  const [first] = done?.paths ?? [];
  if (first && items.length === 1 && items[0]?.kind !== "dir") void openFile(first);
}

/** Makes a file from `template` and opens it with the cursor where the template says. */
async function makeFrom(template: string, parent: string, name: string): Promise<boolean> {
  const made = await call<{ path: string; line: number; column: number }>("files/createFromTemplate", { parent, name, template });
  if (made) void openFile(made.path, { reveal: { line: made.line, from: made.column, to: made.column } });
  return made !== undefined;
}

/** Asks for the name of the file `template` makes in `folder`, unless it always has the same. */
async function newFromTemplate(folder: string, template: string): Promise<void> {
  const about = await call<{ file: string; fixed: string | null }>("files/template", { template });
  if (!about) return;
  if (about.fixed !== null) await makeFrom(template, folder, about.fixed);
  else useDialogs.setState({ asked: { kind: "template", folder, template, file: about.file } });
}

/** Shows the setting with the templates `entry` stands under: the user's own, or a plugin's. */
async function editTemplates(entry: string): Promise<void> {
  const pages = await call<{ id: string; plugin: string }[]>("settings/pages", {});
  openSettings(pages?.find((page) => entry.startsWith(`${page.plugin}.fileTemplate.`))?.id ?? "templates");
}

/** Follows `files/command` from the core. */
export async function connectFileDialogs(): Promise<void> {
  const client = await core();
  client?.subscribe("files/command", (params) => {
    const { command, args } = (params ?? {}) as {
      command?: string;
      args?: { item?: FileItem; items?: FileItem[]; target?: FileItem; template?: string } | null;
    };
    if (command === "drop") {
      if (args?.target && args.items) void dropInto(args.items, args.target);
      return;
    }
    if (command === "editTemplates") {
      void editTemplates(args?.template ?? "");
      return;
    }
    const item = args?.item;
    if (!item || typeof item.path !== "string") return;
    const dir = item.kind === "dir";
    const items = outermost(args?.items?.length ? args.items : [item]);
    switch (command) {
      case "newFile":
      case "newFolder":
        useDialogs.setState({ asked: { kind: "create", folder: dir ? item.path : folderOf(item.path), dir: command === "newFolder" } });
        break;
      case "newFromTemplate":
        if (typeof args?.template === "string") void newFromTemplate(dir ? item.path : folderOf(item.path), args.template);
        break;
      case "rename":
        useDialogs.setState({ asked: { kind: "rename", item } });
        break;
      case "delete":
        useDialogs.setState({ asked: { kind: "delete", items } });
        break;
      case "cut":
      case "copy":
        keep(items, command === "cut");
        break;
      case "paste":
        void paste(item);
        break;
      case "move":
        // A file its language can move (a Java class) goes through the move refactoring.
        void (dir ? Promise.resolve<Outcome>("plain") : moveThroughLanguage(item.path)).then((outcome) => {
          if (outcome === "plain") useDialogs.setState({ asked: { kind: "move", item } });
        });
        break;
      case "reveal":
        void call("files/reveal", { path: item.path });
        break;
    }
  });
}

const close = () => useDialogs.setState({ asked: null, busy: false });

/** The folder of `path` relative to the project, `""` for the project's own. */
function relativeFolder(path: string): string {
  const view = boot().view;
  const root = view.kind === "project" ? view.project.path : "";
  const folder = folderOf(path);
  return folder.startsWith(root) ? folder.slice(root.length).replace(/^[\\/]/, "") : folder;
}

function projectPath(relative: string): string {
  const view = boot().view;
  const root = view.kind === "project" ? view.project.path : "";
  return relative.trim() === "" ? root : `${root}/${relative.trim().replace(/^[\\/]+/, "")}`;
}

/** Asks for a name: a new file's or folder's, a new one for a file, or a folder to move to. */
function NameDialog({ asked }: { asked: Extract<Asked, { kind: "create" | "rename" | "move" | "template" }> }) {
  const { t } = useTranslation();
  const busy = useDialogs((state) => state.busy);
  // The last folder of several shown in one row (`com.shop`) is the one renamed.
  const initial =
    asked.kind === "rename" ? nameOf(asked.item.path) : asked.kind === "move" ? relativeFolder(asked.item.path) : "";
  const [name, setName] = useState(initial);
  // Whether the code that names it changes with it, and text that only mentions it.
  const [references, setReferences] = useState(true);
  const [mentions, setMentions] = useState(false);
  const moves = asked.kind === "rename" || asked.kind === "move";
  const input = useRef<HTMLInputElement>(null);
  // Renaming selects the name without its extension, as the part usually changed.
  useEffect(() => {
    const field = input.current;
    if (!field) return;
    field.focus();
    const dot = initial.lastIndexOf(".");
    field.setSelectionRange(0, dot > 0 && asked.kind === "rename" && asked.item.kind !== "dir" ? dot : initial.length);
  }, [initial, asked]);
  const ready = (name.trim() !== "" || asked.kind === "move") && name !== initial;
  /** Renames or moves the item, with the code that uses it unless that is not wanted. */
  const change = async (item: FileItem, preview: boolean) => {
    const how: How = { mentions, preview };
    const renames = asked.kind === "rename";
    const typed = name.trim();
    const to = renames ? `${folderOf(item.path)}/${typed}` : `${projectPath(typed).replace(/[\\/]+$/, "")}/${nameOf(item.path)}`;
    // What cannot be done as files is refused as files.
    const possible = renames ? !/[\\/]/.test(typed) : !isWithin(to, item.path);
    let outcome: Outcome = "plain";
    if (references && possible) {
      // A file named after what it declares (a Java class) is renamed with it.
      if (renames && item.kind !== "dir") outcome = await told(renameThroughLanguage(item.path, typed, how));
      if (outcome === "plain") outcome = await told(moveWithCode(item.path, to, how));
    }
    if (outcome === "plain" && preview && possible) {
      const title = renames ? "refactor.files.renames" : "refactor.files.moves";
      await refactor({ title, titleParams: { name: nameOf(item.path), to: nameOf(renames ? to : folderOf(to)) }, changes: [{ path: item.path, kind: "move", to }] }, null, true);
      outcome = "done";
    }
    if (outcome !== "plain") return close();
    const done = renames
      ? await call("files/rename", { path: item.path, name: typed })
      : await call("files/move", { paths: [item.path], folder: projectPath(typed) });
    if (done) close();
    else useDialogs.setState({ busy: false });
  };
  const submit = async (preview = false) => {
    if (!ready || busy) return;
    useDialogs.setState({ busy: true });
    if (asked.kind === "template") {
      const made = await makeFrom(asked.template, asked.folder, name.trim());
      useDialogs.setState({ busy: false });
      if (made) close();
    } else if (asked.kind === "create") {
      const made = await call<{ path: string }>("files/create", { parent: asked.folder, name: name.trim(), kind: asked.dir ? "dir" : "file" });
      useDialogs.setState({ busy: false });
      if (!made) return;
      close();
      if (!asked.dir) void openFile(made.path);
    } else {
      await change(asked.item, preview);
    }
  };
  const title =
    asked.kind === "rename"
      ? t("files.rename", { name: initial })
      : asked.kind === "move"
        ? t("files.move", { name: asked.item.name ?? nameOf(asked.item.path) })
        : asked.kind === "template"
          ? t("files.newFromTemplate")
          : t(asked.dir ? "files.newFolder" : "files.newFile");
  return (
    <Modal
      open
      onOpenChange={(open) => !open && close()}
      title={title}
      description={
        asked.kind === "create" && !asked.dir
          ? t("files.newFileHint")
          : asked.kind === "move"
            ? t("files.moveHint")
            : asked.kind === "template"
              ? t("files.templateFile", { file: asked.file.replace("$NAME$", name.trim() || "…") })
              : undefined
      }
      closeLabel={t("common.close")}
      size="sm"
      busy={busy}
      footer={
        <>
          <Button disabled={busy} onClick={close}>
            {t("common.cancel")}
          </Button>
          {moves ? (
            <Button disabled={!ready || busy} onClick={() => void submit(true)}>
              {t("files.preview")}
            </Button>
          ) : null}
          <Button variant="primary" disabled={!ready} loading={busy} onClick={() => void submit()}>
            {t(asked.kind === "rename" ? "files.renameApply" : asked.kind === "move" ? "files.moveApply" : "files.create")}
          </Button>
        </>
      }
    >
      <form
        className="flex flex-col gap-3 p-4"
        onSubmit={(event) => {
          event.preventDefault();
          void submit();
        }}
      >
        <Input ref={input} value={name} aria-label={t("files.name")} onChange={(event) => setName(event.target.value)} />
        {moves ? (
          <>
            <Checkbox checked={references} onCheckedChange={setReferences} disabled={busy} label={t("files.references")} description={t("files.referencesHint")} />
            <Checkbox checked={references && mentions} onCheckedChange={setMentions} disabled={busy || !references} label={t("files.mentions")} />
          </>
        ) : null}
      </form>
    </Modal>
  );
}

/** The project view's file dialogs; mounted once in the app. */
export function FileDialogs() {
  const { t } = useTranslation();
  const asked = useDialogs((state) => state.asked);
  const busy = useDialogs((state) => state.busy);
  if (!asked) return null;
  if (asked.kind === "delete") {
    const [first] = asked.items;
    const name = first ? (first.name ?? nameOf(first.path)) : "";
    return (
      <ConfirmDialog
        open
        onOpenChange={(open) => !open && close()}
        title={t("files.deleteTitle", { count: asked.items.length, name })}
        message={asked.items.length > 1 ? t("files.deleteSeveral") : t("files.deleteBody", { folder: String(first?.kind === "dir") })}
        confirmLabel={t("files.deleteApply")}
        cancelLabel={t("common.cancel")}
        closeLabel={t("common.close")}
        danger
        busy={busy}
        onConfirm={() => {
          useDialogs.setState({ busy: true });
          void call("files/trash", { paths: asked.items.map((item) => item.path) }).then((done) => {
            if (done === undefined) useDialogs.setState({ busy: false });
            else close();
          });
        }}
      />
    );
  }
  const key = asked.kind === "create" ? asked.folder : asked.kind === "template" ? `${asked.template}:${asked.folder}` : `${asked.kind}:${asked.item.path}`;
  return <NameDialog key={key} asked={asked} />;
}
