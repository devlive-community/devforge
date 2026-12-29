// Shown instead of running what has no SDK to run with; leads to where one is chosen or added.
import { ConfirmDialog } from "@devforge/ui";
import { useTranslation } from "react-i18next";

import { errorMessage } from "../errors.ts";
import { openSettings } from "../settings/store.ts";
import { call, useRun } from "./store.ts";

interface Page {
  id: string;
  plugin: string;
  sdks?: boolean;
}

/** Opens the settings where an SDK of `kind` is chosen, else those of `plugin`. */
async function choose(kind: string, plugin: unknown): Promise<void> {
  const pages = await call<Page[]>("settings/pages").catch(() => []);
  const page = (kind && pages.find((one) => one.sdks)) || pages.find((one) => one.plugin === plugin);
  openSettings(page?.id ?? null, kind || null);
}

export function NoSdkDialog() {
  const { t } = useTranslation();
  const error = useRun((state) => state.noSdk);
  if (!error) return null;
  const close = () => useRun.setState({ noSdk: null });
  return (
    <ConfirmDialog
      open
      onOpenChange={(open) => !open && close()}
      title={t("run.noSdk.title")}
      message={errorMessage(error)}
      confirmLabel={t("run.noSdk.choose")}
      cancelLabel={t("run.noSdk.cancel")}
      closeLabel={t("run.noSdk.cancel")}
      onConfirm={() => {
        close();
        void choose(String(error.params?.sdk ?? ""), error.params?.plugin);
      }}
    />
  );
}
