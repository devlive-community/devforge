// The tab of a file that is not text: shown by a plugin's viewer of bytes, if there is one.

import type { BinaryFile } from "@devforge/plugin-ui";
import { Button, Empty, cn } from "@devforge/ui";
import { FileQuestion } from "lucide-react";
import { useEffect, useMemo, useRef } from "react";
import { useTranslation } from "react-i18next";

import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { PluginModule } from "../workbench/PluginModule.tsx";
import { useFileEditor } from "./fileEditors.ts";
import type { Tab } from "./layout.ts";
import { openAsText } from "./store.ts";

function fileOf(tab: Tab): BinaryFile {
  const { path, name } = tab.document;
  return {
    path,
    name,
    size: tab.binary ?? 0,
    async bytes(from, length) {
      try {
        const client = await core();
        const { data } = (await client?.request<{ data: string }>("files/bytes", { path, from, length })) ?? { data: "" };
        return Uint8Array.from(atob(data), (char) => char.charCodeAt(0));
      } catch (reason) {
        throw new Error(errorText(reason));
      }
    },
  };
}

export function BinaryPane({ group, tab, visible, focus }: { group: string; tab: Tab; visible: boolean; focus: boolean }) {
  const { t } = useTranslation();
  const box = useRef<HTMLDivElement>(null);
  const editor = useFileEditor(tab.document.path, true);
  const given = useMemo(() => ({ file: fileOf(tab) }), [tab.document.path, tab.binary]);
  useEffect(() => {
    if (visible && focus && !box.current?.contains(document.activeElement)) box.current?.focus();
  }, [visible, focus]);
  return (
    <div ref={box} tabIndex={-1} className={cn("flex min-h-0 min-w-0 flex-1 flex-col outline-none", !visible && "hidden")}>
      {editor ? (
        <PluginModule plugin={editor.plugin} module={editor.module} version={editor.version} given={given} />
      ) : (
        <div className="flex flex-1 items-center justify-center bg-bg">
          <Empty
            icon={<FileQuestion size={32} strokeWidth={1.5} />}
            title={t("editor.binary")}
            description={t("editor.binaryHint", { size: tab.binary ?? 0 })}
            action={<Button onClick={() => void openAsText(group, tab.key)}>{t("editor.openAsText")}</Button>}
          />
        </div>
      )}
    </div>
  );
}
