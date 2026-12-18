import { createMergeEditor, type MergeEditor } from "@devforge/editor";
import { Button, ConfirmDialog, Modal } from "@devforge/ui";
import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";

import { finishMerge, useMerge, type MergeRequest } from "./store.ts";

interface Counts {
  total: number;
  unresolved: number;
}

function Merge({ request, onEditor }: { request: MergeRequest; onEditor: (editor: MergeEditor | null) => void }) {
  const { t } = useTranslation();
  const host = useRef<HTMLDivElement>(null);
  const [editor, setEditor] = useState<MergeEditor | null>(null);
  const [counts, setCounts] = useState<Counts>({ total: 0, unresolved: 0 });

  useEffect(() => {
    if (!host.current) return;
    const created = createMergeEditor(
      host.current,
      { base: request.base.text, ours: request.ours.text, theirs: request.theirs.text },
      { acceptOurs: t("merge.acceptLeft"), acceptTheirs: t("merge.acceptRight") },
    );
    const refresh = () => setCounts(created.conflicts());
    created.onChange(refresh);
    refresh();
    setEditor(created);
    onEditor(created);
    return () => {
      onEditor(null);
      created.destroy();
    };
  }, [request, onEditor, t]);

  const open = counts.unresolved > 0;
  return (
    <div className="flex h-[min(680px,calc(100vh-160px))] flex-col">
      <div className="flex shrink-0 items-center gap-1.5 border-b border-border px-2 py-1.5">
        <span className="mr-2 text-xs text-fg-muted">
          {counts.total === 0 ? t("merge.noConflicts") : t("merge.remaining", { count: counts.unresolved, total: counts.total })}
        </span>
        <Button size="sm" variant="ghost" disabled={!open} onClick={() => editor?.go(-1)}>
          {t("merge.previous")}
        </Button>
        <Button size="sm" variant="ghost" disabled={!open} onClick={() => editor?.go(1)}>
          {t("merge.next")}
        </Button>
        <span className="mx-1 h-4 w-px bg-border" />
        <Button size="sm" variant="ghost" disabled={!open} onClick={() => editor?.accept("ours")}>
          {t("merge.acceptLeft")}
        </Button>
        <Button size="sm" variant="ghost" disabled={!open} onClick={() => editor?.accept("both")}>
          {t("merge.acceptBoth")}
        </Button>
        <Button size="sm" variant="ghost" disabled={!open} onClick={() => editor?.accept("theirs")}>
          {t("merge.acceptRight")}
        </Button>
        <span className="flex-1" />
        <Button size="sm" variant="ghost" disabled={!open} onClick={() => editor?.acceptAll("ours")}>
          {t("merge.allLeft")}
        </Button>
        <Button size="sm" variant="ghost" disabled={!open} onClick={() => editor?.acceptAll("theirs")}>
          {t("merge.allRight")}
        </Button>
      </div>
      <div className="grid shrink-0 grid-cols-3 border-b border-border text-xs text-fg-muted">
        <div className="truncate px-3 py-1.5">{request.ours.title || t("merge.left")}</div>
        <div className="truncate border-l border-border px-3 py-1.5 font-medium text-fg">{t("merge.result")}</div>
        <div className="truncate border-l border-border px-3 py-1.5">{request.theirs.title || t("merge.right")}</div>
      </div>
      <div ref={host} className="relative min-h-0 flex-1" />
    </div>
  );
}

/** The three-way merge a plugin asked for: both versions and the result between them. */
export function MergeDialog() {
  const { t } = useTranslation();
  const shown = useMerge((state) => state.shown);
  const editor = useRef<MergeEditor | null>(null);
  const [asking, setAsking] = useState(false);
  const onEditor = useCallback((next: MergeEditor | null) => {
    editor.current = next;
  }, []);

  useEffect(() => setAsking(false), [shown]);

  const apply = (force: boolean) => {
    const current = editor.current;
    if (!current) return;
    if (!force && current.conflicts().unresolved > 0) {
      setAsking(true);
      return;
    }
    finishMerge(current.result());
  };

  return (
    <>
      <Modal
        open={shown !== null}
        onOpenChange={(next) => !next && finishMerge(null)}
        title={shown?.request.title || t("merge.title")}
        closeLabel={t("common.close")}
        size="xl"
        dismissible={false}
        className="w-[min(1400px,calc(100vw-48px))]"
        footer={
          <>
            <Button variant="ghost" onClick={() => finishMerge(null)}>
              {t("common.cancel")}
            </Button>
            <Button variant="primary" onClick={() => apply(false)}>
              {t("merge.apply")}
            </Button>
          </>
        }
      >
        {shown ? (
          <Merge request={shown.request} onEditor={onEditor} />
        ) : null}
      </Modal>
      <ConfirmDialog
        open={asking}
        onOpenChange={setAsking}
        title={t("merge.unresolvedTitle")}
        message={t("merge.unresolvedMessage", { count: editor.current?.conflicts().unresolved ?? 0 })}
        confirmLabel={t("merge.apply")}
        cancelLabel={t("common.cancel")}
        closeLabel={t("common.close")}
        onConfirm={() => apply(true)}
      />
    </>
  );
}
