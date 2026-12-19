import { Button, Checkbox, Modal } from "@devforge/ui";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { create } from "zustand";

/** What an inline at the cursor writes out, as the language's service says. */
export interface InlineSubject {
  /** `variable`, `constant`, `field`, `method`, or another word of the plugin. */
  kind: string;
  name: string;
  occurrences: number;
  /** Whether the cursor is at one use, which can be inlined alone. */
  here: boolean;
}

/** Everywhere or here, and whether to look the changes over first. */
export interface InlineChoice {
  all: boolean;
  preview: boolean;
}

interface DialogState {
  asked: InlineSubject | null;
  done: ((choice: InlineChoice | null) => void) | null;
}

const useDialog = create<DialogState>()(() => ({ asked: null, done: null }));

const KINDS = ["variable", "constant", "field", "method"];

/** Asks how to inline `subject`; `null` when the user closed the dialog. */
export function askInline(subject: InlineSubject): Promise<InlineChoice | null> {
  useDialog.getState().done?.(null);
  return new Promise((resolve) => useDialog.setState({ asked: subject, done: resolve }));
}

function finish(choice: InlineChoice | null) {
  const { done } = useDialog.getState();
  useDialog.setState({ asked: null, done: null });
  done?.(choice);
}

function Body({ subject }: { subject: InlineSubject }) {
  const { t } = useTranslation();
  const [onlyHere, setOnlyHere] = useState(false);
  const submit = (preview: boolean) => finish({ all: !onlyHere, preview });
  return (
    <form
      className="flex flex-col gap-3 p-4"
      onSubmit={(event) => {
        event.preventDefault();
        submit(false);
      }}
    >
      <div className="text-[13px] text-fg-muted">{t("editor.inline.uses", { count: subject.occurrences })}</div>
      {subject.here ? <Checkbox checked={onlyHere} onCheckedChange={setOnlyHere} label={t("editor.inline.here")} /> : null}
      <div className="flex items-center justify-end gap-2">
        <Button variant="ghost" onClick={() => finish(null)}>
          {t("common.cancel")}
        </Button>
        <Button variant="secondary" onClick={() => submit(true)}>
          {t("editor.inline.preview")}
        </Button>
        <Button variant="primary" type="submit">
          {t("editor.inline.apply")}
        </Button>
      </div>
    </form>
  );
}

/** Refactor > Inline: everywhere, or only at the use under the cursor. */
export function InlineDialog() {
  const { t } = useTranslation();
  const asked = useDialog((state) => state.asked);
  const key = asked && KINDS.includes(asked.kind) ? `editor.inline.${asked.kind}` : "editor.inline.other";
  const title = asked ? t(key as never, { name: asked.name }) : "";
  return (
    <Modal open={asked !== null} onOpenChange={(next) => !next && finish(null)} title={title} closeLabel={t("common.close")}>
      {asked ? <Body key={`${asked.kind}:${asked.name}`} subject={asked} /> : null}
    </Modal>
  );
}
