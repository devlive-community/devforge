// Output from elsewhere, such as a stack trace of a server's log, to show in the run console.

import { Button, Modal, Textarea } from "@devforge/ui";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { setPasting, showPasted, useRun } from "./store.ts";

export function PasteDialog() {
  const { t } = useTranslation();
  const open = useRun((state) => state.pasting);
  const [text, setText] = useState("");
  useEffect(() => {
    if (open) setText("");
  }, [open]);
  return (
    <Modal
      open={open}
      onOpenChange={setPasting}
      closeLabel={t("common.close")}
      size="lg"
      dismissible={false}
      title={t("run.paste.title")}
      footer={
        <>
          <Button onClick={() => setPasting(false)}>{t("common.cancel")}</Button>
          <Button variant="primary" disabled={text.trim() === ""} onClick={() => showPasted(text)}>
            {t("run.paste.show")}
          </Button>
        </>
      }
    >
      <p className="mb-2 text-xs text-fg-muted">{t("run.paste.hint")}</p>
      <Textarea autoFocus mono rows={14} value={text} onValueChange={setText} aria-label={t("run.paste.label")} className="w-full resize-none" />
    </Modal>
  );
}
