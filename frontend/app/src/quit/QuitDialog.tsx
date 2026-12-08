// The question before quitting (quit.rs): the core asks the page of the window the quit came
// from with `app/quitRequested`; the page acknowledges at once, then answers with `app/quit`.

import { Button, Checkbox, Modal, toast } from "@devforge/ui";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { create } from "zustand";

import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";

interface QuitRequest {
  seq: number;
  /** Documents with unsaved changes. */
  unsaved: number;
  /** Background tasks still queued or running. */
  tasks: number;
}

export const useQuit = create<{ request: QuitRequest | null }>()(() => ({ request: null }));

export async function connectQuit(): Promise<void> {
  const client = await core();
  client?.subscribe("app/quitRequested", (params) => {
    const request = params as QuitRequest;
    // Acknowledged first, so the core knows the question is shown and waits for the answer.
    void client.request("app/quitAck", { seq: request.seq }).catch(() => undefined);
    useQuit.setState({ request });
  });
}

async function answer(dontAskAgain: boolean, saveAll: boolean): Promise<boolean> {
  const client = await core();
  if (!client) return false;
  try {
    await client.request("app/quit", { dontAskAgain, saveAll });
    return true;
  } catch (reason) {
    toast({ title: errorText(reason), tone: "danger" });
    return false;
  }
}

export function QuitDialog() {
  const { t } = useTranslation();
  const request = useQuit((state) => state.request);
  const [dontAsk, setDontAsk] = useState(false);
  const [busy, setBusy] = useState<"save" | "quit" | null>(null);
  const close = () => {
    useQuit.setState({ request: null });
    setDontAsk(false);
  };
  const quit = async (saveAll: boolean) => {
    setBusy(saveAll ? "save" : "quit");
    const quitting = await answer(dontAsk, saveAll);
    setBusy(null);
    if (!quitting) close();
  };
  const unsaved = request?.unsaved ?? 0;
  const tasks = request?.tasks ?? 0;
  return (
    <Modal
      open={request !== null}
      onOpenChange={(open) => {
        if (!open && busy === null) close();
      }}
      title={t("quit.title", { app: t("app.name") })}
      description={unsaved > 0 ? t("quit.unsaved", { count: unsaved }) : t("quit.hint")}
      closeLabel={t("common.close")}
      size="sm"
      footer={
        <>
          <Button variant="ghost" disabled={busy !== null} onClick={close}>
            {t("common.cancel")}
          </Button>
          {unsaved > 0 ? (
            <>
              <Button variant="outline" loading={busy === "quit"} disabled={busy !== null} onClick={() => void quit(false)}>
                {t("quit.discard")}
              </Button>
              <Button variant="primary" loading={busy === "save"} disabled={busy !== null} onClick={() => void quit(true)}>
                {t("quit.saveAndQuit")}
              </Button>
            </>
          ) : (
            <Button variant="danger" loading={busy === "quit"} disabled={busy !== null} onClick={() => void quit(false)}>
              {t("quit.quit")}
            </Button>
          )}
        </>
      }
    >
      <div className="flex flex-col gap-3">
        {tasks > 0 && (
          <p className="rounded-control bg-warning-soft p-2 text-xs text-warning">{t("quit.tasks", { count: tasks })}</p>
        )}
        <Checkbox
          checked={dontAsk}
          onCheckedChange={setDontAsk}
          label={t("quit.dontAskAgain")}
          description={unsaved > 0 ? t("quit.dontAskAgainUnsaved") : undefined}
          disabled={busy !== null}
        />
      </div>
    </Modal>
  );
}
