// The settings dialog's page for sharing settings with other computers through a folder.

import { Button, Spinner, toast } from "@devforge/ui";
import { CircleAlert } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";

/** The settings dialog's page id for sharing settings. */
export const SYNC_PAGE = ":sync";

/** How often the state is asked for while the page shows. */
const REFRESH_MS = 3000;

interface SyncState {
  folder: string | null;
  others: number;
  /** When the files were last compared, in milliseconds. */
  at: number | null;
  error: { code: string; params?: Record<string, unknown> } | null;
}

async function call(method: string): Promise<SyncState> {
  const client = await core();
  if (!client) throw new Error("no core");
  return client.request<SyncState>(method, null);
}

export function SyncPage() {
  const { t, i18n } = useTranslation();
  const [state, setState] = useState<SyncState | null>(null);
  const [busy, setBusy] = useState(false);

  const run = useCallback(async (method: string) => {
    setBusy(true);
    try {
      setState(await call(method));
    } catch (reason) {
      toast({ title: errorText(reason), tone: "danger" });
    } finally {
      setBusy(false);
    }
  }, []);

  useEffect(() => {
    let live = true;
    const ask = () =>
      call("settingsSync/state").then(
        (found) => live && setState(found),
        (reason: unknown) => live && toast({ title: errorText(reason), tone: "danger" }),
      );
    void ask();
    const timer = setInterval(() => void ask(), REFRESH_MS);
    return () => {
      live = false;
      clearInterval(timer);
    };
  }, []);

  if (!state) {
    return (
      <div className="flex h-full items-center justify-center">
        <Spinner className="size-4" />
      </div>
    );
  }
  return (
    <div className="space-y-3 py-2 text-[13px]">
      <h3 className="pt-2 text-sm font-semibold text-fg">{t("settings.sync.title")}</h3>
      <p className="text-fg-muted">{t("settings.sync.about")}</p>
      {state.folder ? (
        <>
          <div className="space-y-1 rounded-card border border-border bg-surface px-3 py-2">
            <p className="break-all font-mono text-xs text-fg">{state.folder}</p>
            <p className="text-xs text-fg-muted">{t("settings.sync.others", { count: state.others })}</p>
            {state.at !== null && (
              <p className="text-xs text-fg-muted">{t("settings.sync.at", { time: new Date(state.at).toLocaleTimeString(i18n.language) })}</p>
            )}
            {state.error && (
              <p role="alert" className="flex items-start gap-1 text-xs text-danger">
                <CircleAlert size={13} className="mt-px shrink-0" />
                {errorText(state.error)}
              </p>
            )}
          </div>
          <div className="flex gap-2">
            <Button size="sm" disabled={busy} onClick={() => void run("settingsSync/now")}>
              {t("settings.sync.now")}
            </Button>
            <Button size="sm" variant="ghost" disabled={busy} onClick={() => void run("settingsSync/leave")}>
              {t("settings.sync.leave")}
            </Button>
          </div>
        </>
      ) : (
        <Button size="sm" variant="primary" disabled={busy} onClick={() => void run("settingsSync/join")}>
          {t("settings.sync.join")}
        </Button>
      )}
      <p className="text-xs text-fg-subtle">{t("settings.sync.left")}</p>
    </div>
  );
}
