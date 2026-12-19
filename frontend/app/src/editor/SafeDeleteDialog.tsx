import { Button, Modal } from "@devforge/ui";
import { useTranslation } from "react-i18next";
import { create } from "zustand";

/** What a safe delete at the cursor deletes, as the language's service says. */
export interface DeleteSubject {
  /** `class`, `method`, `field`, `variable`, `parameter`, or another word of the plugin. */
  kind: string;
  name: string;
  /** How many usages there are outside what is deleted. */
  usages: number;
}

interface DialogState {
  asked: DeleteSubject | null;
  done: ((preview: boolean | null) => void) | null;
}

const useDialog = create<DialogState>()(() => ({ asked: null, done: null }));

const KINDS = ["class", "method", "field", "variable", "parameter"];

/** Asks whether to delete `subject`: `true` to look the changes over first, `null` when the
 * user closed the dialog. */
export function askSafeDelete(subject: DeleteSubject): Promise<boolean | null> {
  useDialog.getState().done?.(null);
  return new Promise((resolve) => useDialog.setState({ asked: subject, done: resolve }));
}

function finish(preview: boolean | null) {
  const { done } = useDialog.getState();
  useDialog.setState({ asked: null, done: null });
  done?.(preview);
}

/** Refactor > Safe Delete: what is deleted and how often it is still used. */
export function SafeDeleteDialog() {
  const { t } = useTranslation();
  const asked = useDialog((state) => state.asked);
  const key = asked && KINDS.includes(asked.kind) ? `editor.safeDelete.${asked.kind}` : "editor.safeDelete.other";
  return (
    <Modal open={asked !== null} onOpenChange={(next) => !next && finish(null)} title={asked ? t(key as never, { name: asked.name }) : ""} closeLabel={t("common.close")}>
      {asked ? (
        <form
          className="flex flex-col gap-3 p-4"
          onSubmit={(event) => {
            event.preventDefault();
            finish(false);
          }}
        >
          <div className={`text-[13px] ${asked.usages > 0 ? "text-warning" : "text-fg-muted"}`}>{t("editor.safeDelete.usages", { count: asked.usages })}</div>
          <div className="flex items-center justify-end gap-2">
            <Button variant="ghost" onClick={() => finish(null)}>
              {t("common.cancel")}
            </Button>
            <Button variant="secondary" onClick={() => finish(true)}>
              {t("editor.safeDelete.preview")}
            </Button>
            <Button variant="primary" type="submit">
              {t("editor.safeDelete.apply")}
            </Button>
          </div>
        </form>
      ) : null}
    </Modal>
  );
}
