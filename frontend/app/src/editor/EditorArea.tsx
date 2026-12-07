import { Empty } from "@devforge/ui";
import { FileText } from "lucide-react";
import { useTranslation } from "react-i18next";

import { EditorPane } from "./EditorPane.tsx";
import { useEditor } from "./store.ts";

/** The editor area: the open document, or a hint how to open one. */
export function EditorArea() {
  const { t } = useTranslation();
  const { document, dirty } = useEditor();
  if (!document) {
    return (
      <div className="flex flex-1 items-center justify-center">
        <Empty
          icon={<FileText size={32} strokeWidth={1.5} />}
          title={t("editor.empty")}
          description={t("editor.emptyHint")}
        />
      </div>
    );
  }
  return (
    <div className="flex min-w-0 flex-1 flex-col">
      <div className="flex h-8 shrink-0 items-center gap-1.5 border-b border-border bg-surface px-3 text-[13px]">
        <span className="truncate text-fg">
          {document.name}
        </span>
        {dirty && <span aria-label={t("editor.modified")} className="size-1.5 shrink-0 rounded-full bg-fg-muted" />}
        <span className="ml-2 truncate text-xs text-fg-subtle">{document.path}</span>
      </div>
      <EditorPane document={document} />
    </div>
  );
}
