import { createDiffView } from "@devforge/editor";
import { Modal } from "@devforge/ui";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";

import { PictureComparison } from "./PictureComparison.tsx";
import { closeDiff, useDiff, type DiffRequest, type DiffSide, type PictureSide } from "./store.ts";

function TextComparison({ left, right }: { left: DiffSide; right: DiffSide }) {
  const { t } = useTranslation();
  const host = useRef<HTMLDivElement>(null);
  const [chunks, setChunks] = useState<number | null>(null);

  useEffect(() => {
    if (!host.current) return;
    const view = createDiffView(host.current, left.text, right.text, t("diff.unchanged", { count: "$" }));
    setChunks(view.chunks);
    return () => view.destroy();
  }, [left, right, t]);

  return (
    <>
      {chunks === 0 ? <div className="shrink-0 px-3 py-1.5 text-xs text-fg-muted">{t("diff.identical")}</div> : null}
      <div ref={host} className="relative min-h-0 flex-1 overflow-auto [&_.cm-mergeView]:h-full" />
    </>
  );
}

function Comparison({ request }: { request: DiffRequest }) {
  return (
    <div className="flex h-[min(640px,calc(100vh-120px))] flex-col">
      <div className="grid shrink-0 grid-cols-2 border-b border-border text-xs text-fg-muted">
        <div className="truncate px-3 py-1.5">{request.left.title}</div>
        <div className="truncate border-l border-border px-3 py-1.5">{request.right.title}</div>
      </div>
      {"text" in request.left ? (
        <TextComparison left={request.left} right={request.right as DiffSide} />
      ) : (
        <PictureComparison left={request.left.picture} right={(request.right as PictureSide).picture} />
      )}
    </div>
  );
}

/** The comparison a plugin asked for, side by side. */
export function DiffDialog() {
  const { t } = useTranslation();
  const shown = useDiff((state) => state.shown);
  return (
    <Modal
      open={shown !== null}
      onOpenChange={(next) => !next && closeDiff()}
      title={shown?.title || t("diff.title")}
      closeLabel={t("common.close")}
      size="xl"
      dismissible={false}
    >
      {shown ? <Comparison request={shown} /> : null}
    </Modal>
  );
}
