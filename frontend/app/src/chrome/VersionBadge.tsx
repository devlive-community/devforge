import { cn } from "@devforge/ui";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { core } from "../dfp.ts";
import { useLicense } from "../license/license.ts";

interface AppInfo {
  version: string;
}

/** The core's version, once the session with it is up. */
export function VersionBadge({ className }: { className?: string | undefined }) {
  const { t } = useTranslation();
  const [version, setVersion] = useState<string>();
  const license = useLicense();
  useEffect(() => {
    let live = true;
    void core()
      ?.then((client) => client.request<AppInfo>("app/info"))
      .then((info) => {
        if (live) setVersion(info.version);
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, []);
  if (!version) return null;
  return (
    <span data-tauri-drag-region className={cn("ml-2 text-xs text-fg-muted", className)}>
      {t("app.version", { version })}
      {license && ` · ${t(`license.edition.${license.edition}`)}`}
    </span>
  );
}
