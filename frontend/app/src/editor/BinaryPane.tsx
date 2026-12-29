// The tab of a file that is not text: shown by a plugin's viewer of bytes, if there is one.

import { Button, Empty, cn } from "@devforge/ui";
import { FileQuestion } from "lucide-react";
import { useEffect, useMemo, useRef } from "react";
import { useTranslation } from "react-i18next";

import { PluginModule } from "../workbench/PluginModule.tsx";
import { binaryFile } from "./binaryFile.ts";
import { useFileEditor } from "./fileEditors.ts";
import { mayTakeFocus } from "./focus.ts";
import { useFreshSize } from "./freshSize.ts";
import type { Tab } from "./layout.ts";
import { openAsText } from "./store.ts";

export function BinaryPane({ group, tab, visible, focus }: { group: string; tab: Tab; visible: boolean; focus: boolean }) {
  const { t } = useTranslation();
  const box = useRef<HTMLDivElement>(null);
  const editor = useFileEditor(tab.document.path, true);
  const { size, turn } = useFreshSize(tab.document.path, tab.binary ?? 0, visible);
  // Another one once the file has changed on disk, so that the viewer reads it anew.
  const given = useMemo(() => ({ file: binaryFile(tab.document.path, tab.document.name, size) }), [tab.document.path, size, turn]);
  useEffect(() => {
    if (visible && focus && mayTakeFocus(tab) && !box.current?.contains(document.activeElement)) box.current?.focus();
  }, [visible, focus, tab.preview]);
  return (
    <div ref={box} tabIndex={-1} className={cn("flex min-h-0 min-w-0 flex-1 flex-col outline-none", !visible && "hidden")}>
      {editor ? (
        <PluginModule plugin={editor.plugin} module={editor.module} version={editor.version} given={given} />
      ) : (
        <div className="flex flex-1 items-center justify-center bg-bg">
          <Empty
            icon={<FileQuestion size={32} strokeWidth={1.5} />}
            title={t("editor.binary")}
            description={t("editor.binaryHint", { size })}
            action={<Button onClick={() => void openAsText(group, tab.key)}>{t("editor.openAsText")}</Button>}
          />
        </div>
      )}
    </div>
  );
}
