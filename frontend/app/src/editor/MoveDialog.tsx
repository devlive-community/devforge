import { Button, Combobox, Modal } from "@devforge/ui";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { create } from "zustand";

/** What a move at the cursor moves, as the language's service says. */
export interface MoveSubject {
  /** `class` or `package`, or another word of the plugin. */
  kind: string;
  name: string;
  from: string;
  packages: string[];
}

/** Where to: the target, and whether to look the changes over first. */
export interface MoveChoice {
  target: string;
  preview: boolean;
}

interface DialogState {
  asked: MoveSubject | null;
  done: ((choice: MoveChoice | null) => void) | null;
}

const useDialog = create<DialogState>()(() => ({ asked: null, done: null }));

/** Asks where `subject` goes; `null` when the user closed the dialog. */
export function askMove(subject: MoveSubject): Promise<MoveChoice | null> {
  useDialog.getState().done?.(null);
  return new Promise((resolve) => useDialog.setState({ asked: subject, done: resolve }));
}

function finish(choice: MoveChoice | null) {
  const { done } = useDialog.getState();
  useDialog.setState({ asked: null, done: null });
  done?.(choice);
}

function Body({ subject }: { subject: MoveSubject }) {
  const { t } = useTranslation();
  const [target, setTarget] = useState(subject.kind === "package" ? subject.name : "");
  const options = useMemo(
    () => subject.packages.filter((p) => p !== subject.from).map((p) => ({ value: p, label: p })),
    [subject],
  );
  const ready = target.trim() !== "" && target.trim() !== subject.from;
  const submit = (preview: boolean) => ready && finish({ target: target.trim(), preview });
  return (
    <form
      className="flex flex-col gap-3 p-4"
      onSubmit={(event) => {
        event.preventDefault();
        submit(false);
      }}
    >
      <div className="text-[13px] text-fg-muted">
        {t("editor.move.from", { from: subject.from || t("editor.move.unnamed") })}
      </div>
      <label className="flex flex-col gap-1 text-[13px]">
        {t(subject.kind === "package" ? "editor.move.toName" : "editor.move.toPackage")}
        <Combobox value={target} onValueChange={setTarget} options={options} aria-label={t("editor.move.toPackage")} className="font-mono" />
      </label>
      <div className="flex items-center justify-end gap-2">
        <Button variant="ghost" onClick={() => finish(null)}>
          {t("common.cancel")}
        </Button>
        <Button variant="secondary" disabled={!ready} onClick={() => submit(true)}>
          {t("editor.move.preview")}
        </Button>
        <Button variant="primary" type="submit" disabled={!ready}>
          {t("editor.move.apply")}
        </Button>
      </div>
    </form>
  );
}

/** Refactor > Move: where the class or package at the cursor goes. */
export function MoveDialog() {
  const { t } = useTranslation();
  const asked = useDialog((state) => state.asked);
  const title = asked ? t(asked.kind === "package" ? "editor.move.package" : "editor.move.class", { name: asked.name }) : "";
  return (
    <Modal open={asked !== null} onOpenChange={(next) => !next && finish(null)} title={title} closeLabel={t("common.close")}>
      {asked ? <Body key={`${asked.kind}:${asked.name}`} subject={asked} /> : null}
    </Modal>
  );
}
