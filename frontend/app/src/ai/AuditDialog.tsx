// The AI request log (`ai/audit`): what was sent to which model, with which files, and what was
// taken out first. Its text is kept only when the AI settings say so.

import { Button, ConfirmDialog, Empty, Modal, ScrollArea } from "@devforge/ui";
import { ScrollText } from "lucide-react";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { errorMessage } from "../errors.ts";
import { call } from "./store.ts";

interface Entry {
  id: number;
  at: number;
  workspace: string | null;
  role: string;
  provider: string;
  model: string;
  files: string[];
  redactions: Record<string, number>;
  input: number;
  output: number;
  outcome: string;
  params?: Record<string, unknown>;
}

const STATES = new Set(["ok", "pending", "cancelled"]);

export function AuditDialog({ open, onOpenChange }: { open: boolean; onOpenChange(open: boolean): void }) {
  const { t, i18n } = useTranslation();
  const [entries, setEntries] = useState<Entry[] | null>(null);
  const [confirming, setConfirming] = useState(false);

  useEffect(() => {
    if (!open) return;
    let live = true;
    void call<Entry[]>("ai/audit", { limit: 200 })
      .then((found) => live && setEntries(found))
      .catch(() => live && setEntries([]));
    return () => {
      live = false;
    };
  }, [open]);

  const clear = async () => {
    await call("ai/clearAudit");
    setEntries([]);
    setConfirming(false);
  };
  const time = new Intl.DateTimeFormat(i18n.language, { dateStyle: "short", timeStyle: "medium" });

  return (
    <Modal
      open={open && entries !== null}
      onOpenChange={onOpenChange}
      title={t("ai.audit.title")}
      description={t("ai.audit.description")}
      closeLabel={t("common.close")}
      size="lg"
      footer={
        <Button variant="secondary" disabled={!entries?.length} onClick={() => setConfirming(true)}>
          {t("ai.audit.clear")}
        </Button>
      }
    >
      <ScrollArea className="h-[420px]">
        {entries?.length ? (
          <table className="w-full text-left text-xs">
            <thead className="sticky top-0 bg-surface text-fg-muted">
              <tr>
                <th className="py-1 pr-3 font-medium whitespace-nowrap">{t("ai.audit.time")}</th>
                <th className="py-1 pr-3 font-medium whitespace-nowrap">{t("ai.audit.role")}</th>
                <th className="py-1 pr-3 font-medium whitespace-nowrap">{t("ai.audit.model")}</th>
                <th className="py-1 pr-3 font-medium whitespace-nowrap">{t("ai.audit.files")}</th>
                <th className="py-1 pr-3 font-medium whitespace-nowrap">{t("ai.audit.tokens")}</th>
                <th className="py-1 font-medium whitespace-nowrap">{t("ai.audit.outcome")}</th>
              </tr>
            </thead>
            <tbody className="text-fg">
              {entries.map((entry) => {
                const redacted = Object.values(entry.redactions).reduce((a, b) => a + b, 0);
                return (
                  <tr key={entry.id} className="border-t border-border align-top">
                    <td className="py-1 pr-2 whitespace-nowrap text-fg-muted">{time.format(entry.at)}</td>
                    <td className="py-1 pr-3 whitespace-nowrap">{i18n.exists(`settings.ai.role.${entry.role}`) ? t(`settings.ai.role.${entry.role}` as never) : entry.role}</td>
                    <td className="max-w-40 py-1 pr-3 break-words">{entry.model}</td>
                    <td className="py-1 pr-2 break-all">
                      {entry.files.join(", ") || "—"}
                      {redacted > 0 ? <div className="text-warning">{t("ai.chat.redacted", { count: redacted })}</div> : null}
                    </td>
                    <td className="py-1 pr-2 whitespace-nowrap">
                      {entry.input || entry.output ? `${entry.input} / ${entry.output}` : "—"}
                    </td>
                    <td className={STATES.has(entry.outcome) ? "py-1 whitespace-nowrap" : "py-1 text-danger"}>
                      {STATES.has(entry.outcome)
                        ? t(`ai.audit.outcomes.${entry.outcome}` as never)
                        : errorMessage({ code: entry.outcome, params: (entry.params ?? {}) as never })}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        ) : (
          <div className="flex h-full items-center justify-center">
            <Empty icon={<ScrollText size={24} strokeWidth={1.5} />} title={t("ai.audit.empty")} />
          </div>
        )}
      </ScrollArea>
      <ConfirmDialog
        open={confirming}
        onOpenChange={setConfirming}
        title={t("ai.audit.clearTitle")}
        message={t("ai.audit.clearDescription")}
        confirmLabel={t("ai.audit.clear")}
        cancelLabel={t("common.cancel")}
        closeLabel={t("common.close")}
        danger
        onConfirm={() => void clear()}
      />
    </Modal>
  );
}
