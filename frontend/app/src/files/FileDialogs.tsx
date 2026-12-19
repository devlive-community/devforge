// The project view's file actions (crates/app/devforge-desktop/src/files.rs): the core tells
// the window `files/command {command, args: {item}}`; this asks for a name or a confirmation,
// then calls `files/*`.

import { Button, ConfirmDialog, Input, Modal, toast } from "@devforge/ui";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { create } from "zustand";

import { core } from "../dfp.ts";
import { openFile } from "../editor/store.ts";
import { errorText } from "../errors.ts";

/** A file or folder of the project view, as its items carry it. */
interface FileItem {
  path: string;
  name?: string;
  kind?: "dir" | "file";
}

type Asked =
  | { kind: "create"; folder: string; dir: boolean }
  | { kind: "rename"; item: FileItem }
  | { kind: "delete"; item: FileItem };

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

/** Follows `files/command` from the core. */
export async function connectFileDialogs(): Promise<void> {
  const client = await core();
  client?.subscribe("files/command", (params) => {
    const { command, args } = (params ?? {}) as { command?: string; args?: { item?: FileItem } | null };
    const item = args?.item;
    if (!item || typeof item.path !== "string") return;
    const dir = item.kind === "dir";
    switch (command) {
      case "newFile":
      case "newFolder":
        useDialogs.setState({ asked: { kind: "create", folder: dir ? item.path : folderOf(item.path), dir: command === "newFolder" } });
        break;
      case "rename":
        useDialogs.setState({ asked: { kind: "rename", item } });
        break;
      case "delete":
        useDialogs.setState({ asked: { kind: "delete", item } });
        break;
      case "reveal":
        void call("files/reveal", { path: item.path });
        break;
    }
  });
}

const close = () => useDialogs.setState({ asked: null, busy: false });

/** Asks for a name: a new file's or folder's, or a new one for a file. */
function NameDialog({ asked }: { asked: Extract<Asked, { kind: "create" | "rename" }> }) {
  const { t } = useTranslation();
  const busy = useDialogs((state) => state.busy);
  const initial = asked.kind === "rename" ? (asked.item.name ?? nameOf(asked.item.path)) : "";
  const [name, setName] = useState(initial);
  const input = useRef<HTMLInputElement>(null);
  // Renaming selects the name without its extension, as the part usually changed.
  useEffect(() => {
    const field = input.current;
    if (!field) return;
    field.focus();
    const dot = initial.lastIndexOf(".");
    field.setSelectionRange(0, dot > 0 && asked.kind === "rename" && asked.item.kind !== "dir" ? dot : initial.length);
  }, [initial, asked]);
  const ready = name.trim() !== "" && name !== initial;
  const submit = async () => {
    if (!ready || busy) return;
    useDialogs.setState({ busy: true });
    if (asked.kind === "create") {
      const made = await call<{ path: string }>("files/create", { parent: asked.folder, name: name.trim(), kind: asked.dir ? "dir" : "file" });
      useDialogs.setState({ busy: false });
      if (!made) return;
      close();
      if (!asked.dir) void openFile(made.path);
    } else {
      const renamed = await call<{ path: string }>("files/rename", { path: asked.item.path, name: name.trim() });
      useDialogs.setState({ busy: false });
      if (renamed) close();
    }
  };
  const title =
    asked.kind === "rename"
      ? t("files.rename", { name: initial })
      : t(asked.dir ? "files.newFolder" : "files.newFile");
  return (
    <Modal
      open
      onOpenChange={(open) => !open && close()}
      title={title}
      description={asked.kind === "create" && !asked.dir ? t("files.newFileHint") : undefined}
      closeLabel={t("common.close")}
      size="sm"
      busy={busy}
      footer={
        <>
          <Button disabled={busy} onClick={close}>
            {t("common.cancel")}
          </Button>
          <Button variant="primary" disabled={!ready} loading={busy} onClick={() => void submit()}>
            {t(asked.kind === "rename" ? "files.renameApply" : "files.create")}
          </Button>
        </>
      }
    >
      <form
        className="p-4"
        onSubmit={(event) => {
          event.preventDefault();
          void submit();
        }}
      >
        <Input ref={input} value={name} aria-label={t("files.name")} onChange={(event) => setName(event.target.value)} />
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
    const name = asked.item.name ?? nameOf(asked.item.path);
    return (
      <ConfirmDialog
        open
        onOpenChange={(open) => !open && close()}
        title={t("files.deleteTitle", { count: 1, name })}
        message={t("files.deleteBody", { folder: String(asked.item.kind === "dir") })}
        confirmLabel={t("files.deleteApply")}
        cancelLabel={t("common.cancel")}
        closeLabel={t("common.close")}
        danger
        busy={busy}
        onConfirm={() => {
          useDialogs.setState({ busy: true });
          void call("files/trash", { paths: [asked.item.path] }).then((done) => {
            if (done === undefined) useDialogs.setState({ busy: false });
            else close();
          });
        }}
      />
    );
  }
  return <NameDialog key={asked.kind === "rename" ? asked.item.path : asked.folder} asked={asked} />;
}
