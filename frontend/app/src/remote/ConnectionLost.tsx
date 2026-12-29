// A project on another computer: its core runs there (remote/client.rs in the shell). When the
// connection is lost the shell says so with `remote/lost`, and `remote/reconnect` asks it for a
// new one.

import { Button, Modal } from "@devforge/ui";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { create } from "zustand";

import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { inShell, shellWindow } from "../shell.ts";

interface Lost {
  host: string;
  /** What the program that reached the other computer said last. */
  reason: string;
}

const useLost = create<{ lost: Lost | null }>()(() => ({ lost: null }));

/** Whether the core cannot be reached now. */
export const connectionLost = () => useLost.getState().lost !== null;

export async function connectRemote(): Promise<void> {
  const client = await core();
  client?.subscribe("remote/lost", (params) => useLost.setState({ lost: params as Lost }));
}

function closeWindow(): void {
  if (inShell()) void shellWindow().close();
}

export function ConnectionLost() {
  const { t } = useTranslation();
  const lost = useLost((state) => state.lost);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const reconnect = async () => {
    setBusy(true);
    try {
      await (await core())?.request("remote/reconnect");
      // The core there is a new one: the page starts over with it.
      window.location.reload();
    } catch (reason) {
      setFailure(errorText(reason));
      setBusy(false);
    }
  };
  const said = failure ?? lost?.reason;
  return (
    <Modal
      open={lost !== null}
      // Nothing in the window works without its core: closing this closes the window.
      onOpenChange={(open) => !open && closeWindow()}
      dismissible={false}
      title={t("remote.lost.title", { host: lost?.host ?? "" })}
      description={t("remote.lost.hint")}
      closeLabel={t("common.close")}
      size="sm"
      footer={
        <>
          <Button variant="ghost" disabled={busy} onClick={closeWindow}>
            {t("remote.lost.closeWindow")}
          </Button>
          <Button variant="primary" loading={busy} disabled={busy} onClick={() => void reconnect()}>
            {t("remote.lost.reconnect")}
          </Button>
        </>
      }
    >
      {said ? <pre className="max-h-32 overflow-auto rounded-control bg-surface-2 p-2 font-mono text-xs whitespace-pre-wrap text-fg-muted">{said}</pre> : null}
    </Modal>
  );
}
