// What is said when a jump, or a look at a name, came to nothing. Without the file's language
// server that is no answer about the code: then that is said, with the way to the plugin's settings.

import type { LanguageInfo } from "@devforge/editor";
import { toast } from "@devforge/ui";
import i18next from "i18next";

import type en from "../locales/en.json";
import { core } from "../dfp.ts";
import { hasPluginText, pluginText } from "../i18n.ts";
import { openSettings } from "../settings/store.ts";

/** What of the language's abilities each kind of question needs; the others are named alike. */
type Kind = keyof typeof en.places.none;
const NEEDS: Partial<Record<Kind, string>> = { documentation: "hover", parameterInfo: "signatureHelp" };

export function nothingFound(kind: Kind, info: LanguageInfo): void {
  const absent = info.absent.find(({ without }) => without.includes(NEEDS[kind] ?? kind));
  const title = i18next.t(`places.none.${kind}`);
  if (!absent) {
    toast({ title });
    return;
  }
  const { plugin, name, state } = absent;
  const language = hasPluginText(plugin, name) ? pluginText(plugin, name, {}) : plugin;
  const settings = async () => {
    const pages = await (await core())?.request<{ id: string; plugin: string }[]>("settings/pages").catch(() => []);
    openSettings(pages?.find((page) => page.plugin === plugin)?.id ?? null);
  };
  const description = i18next.t(`places.absent.${state}`, { name: language });
  if (state === "starting") {
    toast({ title, description });
    return;
  }
  toast({
    title,
    description,
    tone: "warning",
    duration: 10_000,
    action: { label: i18next.t("places.absent.settings"), onClick: () => void settings(), lasting: true },
  });
}
