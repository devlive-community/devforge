// Asks what an AI edit should do: a small dialog with one field, opened from the editor.

import { Button, Modal, Textarea } from "@devforge/ui";
import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { useTranslation } from "react-i18next";
import { create } from "zustand";

interface PromptState {
  open: boolean;
  done: ((instruction: string | null) => void) | null;
}

const usePrompt = create<PromptState>()(() => ({ open: false, done: null }));

/** What the user wants done with the selection; null when they close the dialog. */
export function askInstruction(): Promise<string | null> {
  usePrompt.getState().done?.(null);
  return new Promise((resolve) => usePrompt.setState({ open: true, done: resolve }));
}

function finish(instruction: string | null) {
  const { done } = usePrompt.getState();
  usePrompt.setState({ open: false, done: null });
  done?.(instruction);
}

export function EditPrompt() {
  const { t } = useTranslation();
  const { open } = usePrompt();
  const [text, setText] = useState("");
  const field = useRef<HTMLTextAreaElement>(null);

  useEffect(() => {
    if (!open) return;
    setText("");
    requestAnimationFrame(() => field.current?.focus());
  }, [open]);

  const submit = () => {
    if (text.trim()) finish(text.trim());
  };
  const onKey = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
      event.preventDefault();
      submit();
    }
  };

  return (
    <Modal
      open={open}
      onOpenChange={(next) => !next && finish(null)}
      title={t("ai.edit.title")}
      description={t("ai.edit.description")}
      closeLabel={t("common.close")}
      size="sm"
      footer={
        <>
          <Button variant="secondary" onClick={() => finish(null)}>
            {t("common.cancel")}
          </Button>
          <Button disabled={!text.trim()} onClick={submit}>
            {t("ai.edit.run")}
          </Button>
        </>
      }
    >
      <Textarea ref={field} rows={3} value={text} onValueChange={setText} onKeyDown={onKey} placeholder={t("ai.edit.placeholder")} aria-label={t("ai.edit.title")} />
    </Modal>
  );
}
