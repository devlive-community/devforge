// What an agent session changed: each file with its text before the session and now, and the
// checkpoints to go back to. Opened with its data already fetched.

import { Button, ConfirmDialog, Modal, ScrollArea } from "@devforge/ui";
import { FileDiff, RotateCcw } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";

import { showDiff } from "../diff/store.ts";
import { callsOf, subOf } from "./agentModel.ts";
import { closeReview, rollback, useAgent, type Checkpoint, type FileReview } from "./agentStore.ts";

const STATUS_TONES: Record<FileReview["status"], string> = {
  added: "bg-success-soft text-success",
  deleted: "bg-danger-soft text-danger",
  moved: "bg-info-soft text-info",
  modified: "bg-warning-soft text-warning",
};

export function AgentReview({ review }: { review: { files: FileReview[]; checkpoints: Checkpoint[] } | null }) {
  const { t } = useTranslation();
  const [target, setTarget] = useState<Checkpoint | null>(null);
  // Whether only what the target's sub-agent changed is to go.
  const [alone, setAlone] = useState(false);
  const steps = useAgent((state) => state.steps);
  const [busy, setBusy] = useState(false);
  const kept = review?.checkpoints.filter((c) => !c.rolledBack) ?? [];

  const calls = review ? callsOf(steps) : [];
  /** The sub-agent that made a step, with the title it had. */
  const madeBy = (checkpoint: Checkpoint) => {
    const sub = subOf(checkpoint.call);
    const title = sub && calls.find((state) => state.call.id === sub.call)?.subs?.[sub.index]?.title;
    return sub && { ...sub, title: title ?? t("ai.agent.review.sub") };
  };
  const sameSub = (a: Checkpoint, b: Checkpoint) => {
    const [one, other] = [subOf(a.call), subOf(b.call)];
    return one !== null && one.call === other?.call && one.index === other.index;
  };
  const ask = (checkpoint: Checkpoint, only: boolean) => {
    setAlone(only);
    setTarget(checkpoint);
  };

  const compare = (file: FileReview) => {
    closeReview();
    showDiff({
      title: file.path,
      left: { title: t("ai.agent.review.before"), text: file.before ?? "" },
      right: { title: t("ai.agent.review.after"), text: file.after ?? "" },
    });
  };
  const confirm = async () => {
    if (!target) return;
    setBusy(true);
    try {
      const sub = alone ? subOf(target.call) : null;
      await rollback(sub ?? { to: target.id });
    } finally {
      setBusy(false);
      setTarget(null);
    }
  };

  return (
    <>
      <Modal
        open={review !== null}
        onOpenChange={(open) => !open && closeReview()}
        title={t("ai.agent.review.title")}
        description={t("ai.agent.review.description")}
        closeLabel={t("common.close")}
        size="lg"
        footer={
          <Button
            variant="danger"
            disabled={kept.length === 0}
            onClick={() => kept[0] && ask(kept[0], false)}
          >
            <RotateCcw size={14} />
            {t("ai.agent.review.rollbackAll")}
          </Button>
        }
      >
        <div className="grid h-[420px] grid-cols-2 gap-3">
          <section className="flex min-h-0 flex-col gap-1.5">
            <h3 className="text-xs font-medium text-fg-muted">{t("ai.agent.review.files", { count: review?.files.length ?? 0 })}</h3>
            <ScrollArea className="min-h-0 flex-1 rounded-md border border-border">
              {review && review.files.length === 0 ? (
                <p className="p-3 text-xs text-fg-muted">{t("ai.agent.review.noFiles")}</p>
              ) : (
                <ul className="flex flex-col">
                  {review?.files.map((file) => (
                    <li key={file.path} className="flex items-center gap-2 border-b border-border px-2 py-1.5 text-xs last:border-b-0">
                      <span className={`rounded px-1.5 py-0.5 text-[10px] ${STATUS_TONES[file.status]}`}>
                        {t(`ai.agent.review.status.${file.status}`)}
                      </span>
                      <span className="min-w-0 flex-1 truncate font-mono text-fg" title={file.from ? `${file.from} → ${file.path}` : file.path}>
                        {file.path}
                      </span>
                      <Button size="sm" variant="ghost" onClick={() => compare(file)}>
                        <FileDiff size={12} />
                        {t("ai.agent.review.compare")}
                      </Button>
                    </li>
                  ))}
                </ul>
              )}
            </ScrollArea>
          </section>
          <section className="flex min-h-0 flex-col gap-1.5">
            <h3 className="text-xs font-medium text-fg-muted">{t("ai.agent.review.checkpoints")}</h3>
            <ScrollArea className="min-h-0 flex-1 rounded-md border border-border">
              {review && review.checkpoints.length === 0 ? (
                <p className="p-3 text-xs text-fg-muted">{t("ai.agent.review.noCheckpoints")}</p>
              ) : (
                <ol className="flex flex-col">
                  {review?.checkpoints.map((checkpoint, i) => {
                    const by = madeBy(checkpoint);
                    const first = by && kept.find((other) => sameSub(other, checkpoint)) === checkpoint;
                    return (
                    <li key={checkpoint.id} className="flex items-center gap-2 border-b border-border px-2 py-1.5 text-xs last:border-b-0">
                      <span className="w-5 shrink-0 text-right text-fg-subtle">{i + 1}</span>
                      <div className="flex min-w-0 flex-1 flex-col">
                        <span className={checkpoint.rolledBack ? "font-mono text-fg-subtle line-through" : "font-mono text-fg"}>
                          {checkpoint.tool}
                        </span>
                        <span className="truncate text-fg-muted" title={checkpoint.files.join(", ")}>
                          {checkpoint.files.join(", ")}
                        </span>
                        {by ? (
                          <span className="truncate text-fg-subtle" title={by.title}>
                            {by.title}
                          </span>
                        ) : null}
                        {first ? (
                          <button
                            type="button"
                            className="self-start rounded text-left text-fg-muted hover:text-fg hover:underline focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
                            onClick={() => ask(checkpoint, true)}
                          >
                            {t("ai.agent.review.rollbackSub")}
                          </button>
                        ) : null}
                      </div>
                      {checkpoint.rolledBack ? (
                        <span className="text-fg-subtle">{t("ai.agent.review.rolledBack")}</span>
                      ) : (
                        <Button size="sm" variant="ghost" onClick={() => ask(checkpoint, false)}>
                          <RotateCcw size={12} />
                          {t("ai.agent.review.rollbackTo")}
                        </Button>
                      )}
                    </li>
                    );
                  })}
                </ol>
              )}
            </ScrollArea>
          </section>
        </div>
      </Modal>
      <ConfirmDialog
        open={target !== null}
        onOpenChange={(open) => !open && !busy && setTarget(null)}
        title={t("ai.agent.review.confirmTitle")}
        message={t("ai.agent.review.confirmMessage", {
          count: kept.filter((c) => target !== null && (alone ? sameSub(c, target) : c.id >= target.id)).length,
        })}
        confirmLabel={t("ai.agent.review.confirm")}
        cancelLabel={t("common.cancel")}
        closeLabel={t("common.close")}
        onConfirm={() => void confirm()}
        danger
        busy={busy}
      />
    </>
  );
}
