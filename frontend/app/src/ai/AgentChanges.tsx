// The files the agent changed that wait to be looked at, above the task's text.

import { Button, ConfirmDialog, IconButton } from "@devforge/ui";
import { Check, Undo2 } from "lucide-react";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { acceptFiles, followAgentChanges, openAt, putBackFiles, refreshAgentChanges, useAgentChanges, type ChangedFile } from "./agentChanges.ts";
import { relativeTo } from "./agentModel.ts";
import { workspace } from "./store.ts";

const TONES: Record<ChangedFile["status"], string> = { added: "text-success", deleted: "text-danger", modified: "text-info" };

export function AgentChanges() {
  const { t } = useTranslation();
  const files = useAgentChanges((state) => state.files);
  const [target, setTarget] = useState<ChangedFile[] | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    void followAgentChanges();
    void refreshAgentChanges();
  }, []);

  const putBack = async () => {
    if (!target) return;
    setBusy(true);
    try {
      await putBackFiles(target);
    } finally {
      setBusy(false);
      setTarget(null);
    }
  };

  return (
    <>
      {files.length > 0 ? (
        <section aria-label={t("ai.agent.changes.files", { count: files.length })} className="shrink-0 border-t border-border text-xs">
          <div className="flex items-center gap-1 px-2 py-1">
            <h3 className="min-w-0 flex-1 truncate text-fg-muted">{t("ai.agent.changes.files", { count: files.length })}</h3>
            <Button size="sm" variant="ghost" onClick={() => void acceptFiles(files.map((f) => f.path))}>
              {t("ai.agent.changes.acceptAll")}
            </Button>
            <Button size="sm" variant="ghost" onClick={() => setTarget(files)}>
              {t("ai.agent.changes.rejectAll")}
            </Button>
          </div>
          <ul className="max-h-32 overflow-auto pb-1">
            {files.map((file) => {
              const name = relativeTo(workspace(), file.path);
              return (
                <li key={file.path} className="flex items-center gap-1 px-2 hover:bg-hover">
                  <button
                    type="button"
                    disabled={file.status === "deleted"}
                    title={name}
                    onClick={() => void openAt(file.path)}
                    className="min-w-0 flex-1 truncate rounded text-left font-mono text-fg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:line-through"
                  >
                    {name}
                  </button>
                  <span className={TONES[file.status]}>{t(`ai.agent.review.status.${file.status}`)}</span>
                  <IconButton
                    size="sm"
                    label={t("ai.agent.changes.acceptFile", { file: name })}
                    icon={<Check size={12} />}
                    onClick={() => void acceptFiles([file.path])}
                  />
                  <IconButton
                    size="sm"
                    label={t("ai.agent.changes.rejectFile", { file: name })}
                    icon={<Undo2 size={12} />}
                    onClick={() => setTarget([file])}
                  />
                </li>
              );
            })}
          </ul>
        </section>
      ) : null}
      <ConfirmDialog
        open={target !== null}
        onOpenChange={(open) => !open && !busy && setTarget(null)}
        title={t("ai.agent.changes.confirmTitle")}
        message={t("ai.agent.changes.confirmMessage", { count: target?.length ?? 0 })}
        confirmLabel={t("ai.agent.changes.reject")}
        cancelLabel={t("common.cancel")}
        closeLabel={t("common.close")}
        onConfirm={() => void putBack()}
        danger
        busy={busy}
      />
    </>
  );
}
