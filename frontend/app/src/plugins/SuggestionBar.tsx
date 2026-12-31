// Above a file no installed plugin knows: the marketplace's plugins for it.

import type { DfpError } from "@devforge/protocol";
import { Banner, Button, toast } from "@devforge/ui";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { core, follow } from "../dfp.ts";
import { errorMessage, errorText } from "../errors.ts";
import { LICENSE_PAGE } from "../license/LicensePage.tsx";
import { openSettings, saveSetting, useSettings } from "../settings/store.ts";

interface Offer {
  id: string;
  name: string;
  locked: boolean;
}

interface Suggested {
  kind: string | null;
  plugins: Offer[];
}

/** How many plugins are named; more are found in the marketplace. */
const MOST = 3;
const NOT_SUGGESTED = "marketplace.notSuggested";

/** Kinds of files whose suggestion was closed, until the IDE starts again. */
const closed = new Set<string>();

async function call<T>(method: string, params: unknown): Promise<T | undefined> {
  return (await core())?.request<T>(method, params);
}

export function SuggestionBar({ name }: { name: string }) {
  const { t, i18n } = useTranslation();
  const [found, setFound] = useState<Suggested | null>(null);
  const [installing, setInstalling] = useState<string | null>(null);
  const [asked, ask] = useState(0);
  const locale = i18n.language;

  useEffect(() => {
    const again = () => ask((n) => n + 1);
    const stops = ["marketplace/changed", "plugins/changed", "license/changed"].map((topic) => follow(topic, again));
    return () => {
      for (const stop of stops) stop();
    };
  }, []);
  useEffect(() => {
    let live = true;
    call<Suggested>("marketplace/forFile", { name, locale }).then(
      (answer) => live && setFound(answer ?? null),
      (reason: unknown) => console.warn("marketplace/forFile", reason),
    );
    return () => {
      live = false;
    };
  }, [name, locale, asked]);

  const kind = found?.kind;
  if (!kind || closed.has(kind)) return null;
  const install = async (plugin: Offer) => {
    setInstalling(plugin.id);
    try {
      const done = await call<{ failed: { error: DfpError }[] }>("marketplace/installAll", { ids: [plugin.id], locale });
      const failed = done?.failed[0];
      toast(failed ? { title: errorMessage(failed.error), tone: "danger" } : { title: t("marketplace.suggestInstalled", { name: plugin.name }), tone: "success" });
    } catch (reason) {
      toast({ title: errorText(reason), tone: "danger" });
    } finally {
      setInstalling(null);
      ask((n) => n + 1);
    }
  };
  const never = () => {
    const now = useSettings.getState().values[NOT_SUGGESTED];
    // It goes once that is kept, so that it does not come back.
    saveSetting(NOT_SUGGESTED, [...(Array.isArray(now) ? now : []), kind]).then(
      () => {
        closed.add(kind);
        ask((n) => n + 1);
      },
      (reason: unknown) => toast({ title: errorText(reason), tone: "danger" }),
    );
  };
  const plugins = found.plugins.slice(0, MOST);
  return (
    <Banner
      className="shrink-0"
      closeLabel={t("common.close")}
      onClose={() => {
        closed.add(kind);
        ask((n) => n + 1);
      }}
      actions={
        <>
          {plugins.map((plugin) => (
            <Button
              key={plugin.id}
              size="sm"
              variant="secondary"
              title={plugin.locked ? t("marketplace.locked") : undefined}
              loading={installing === plugin.id}
              disabled={installing !== null}
              onClick={() => (plugin.locked ? openSettings(LICENSE_PAGE) : void install(plugin))}
            >
              {t("marketplace.suggestInstall", { name: plugin.name })}
            </Button>
          ))}
          <Button size="sm" variant="ghost" disabled={installing !== null} onClick={never}>
            {t("marketplace.suggestNever", { kind })}
          </Button>
        </>
      }
    >
      {t("marketplace.suggest", { kind, count: found.plugins.length })}
    </Banner>
  );
}
