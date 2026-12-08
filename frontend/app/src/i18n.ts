// Translations. English ships with the app; every other language comes from language pack
// plugins, merged by the core (crates/app/devforge-desktop/src/i18n.rs). Messages use ICU
// MessageFormat.
import type { DfpClient } from "@devforge/protocol";
import i18next from "i18next";
import ICU from "i18next-icu";
import { initReactI18next } from "react-i18next";

import en from "./locales/en.json";
import { unflatten } from "./messages.ts";

/** The platform's id; its messages are the default namespace. */
export const PLATFORM = "org.devlive.devforge.platform";
export const SOURCE_LOCALE = "en";

export const resources = { [SOURCE_LOCALE]: { [PLATFORM]: en } } as const;

declare module "i18next" {
  interface CustomTypeOptions {
    defaultNS: typeof PLATFORM;
    resources: (typeof resources)[typeof SOURCE_LOCALE];
  }
}

/** What `i18n/state` answers. */
export interface I18nState {
  locale: string;
  preference: string | null;
  available: { locale: string; nativeName: string }[];
}

/** What `i18n/bundle` answers. */
export interface Bundle {
  messages: Record<string, string>;
  untranslated: string[];
}

void i18next
  .use(ICU)
  .use(initReactI18next)
  .init({
    lng: SOURCE_LOCALE,
    fallbackLng: SOURCE_LOCALE,
    ns: [PLATFORM],
    defaultNS: PLATFORM,
    resources,
    interpolation: { escapeValue: false },
    // Re-render when a language pack replaces the messages of the current language.
    react: { bindI18nStore: "added" },
  });

/** Plugins whose messages the page uses, besides the platform's. */
const namespaces = new Set<string>();

async function loadBundle(client: DfpClient, plugin: string, locale: string): Promise<void> {
  const bundle = await client.request<Bundle>("i18n/bundle", { plugin, locale });
  i18next.addResourceBundle(locale, plugin, unflatten(bundle.messages), true, true);
}

/** Shows the interface in the core's active locale. */
async function apply(client: DfpClient): Promise<void> {
  const state = await client.request<I18nState>("i18n/state");
  // English platform messages ship with the page; everything else comes from the core.
  const plugins = state.locale === SOURCE_LOCALE ? [...namespaces] : [PLATFORM, ...namespaces];
  await Promise.all(plugins.map((plugin) => loadBundle(client, plugin, state.locale)));
  await i18next.changeLanguage(state.locale);
  document.documentElement.lang = state.locale;
}

/** Loads the messages of plugins the page starts to show; known ones are skipped. */
export async function loadNamespaces(client: DfpClient, plugins: string[]): Promise<void> {
  const added = [...new Set(plugins)].filter((plugin) => plugin !== PLATFORM && !namespaces.has(plugin));
  for (const plugin of added) namespaces.add(plugin);
  await Promise.all(added.map((plugin) => loadBundle(client, plugin, i18next.language)));
}

/** Translates `key` in the messages of `plugin`. */
export function pluginText(plugin: string, key: string, params: Record<string, unknown> = {}): string {
  return String(i18next.t(key as never, { ...params, ns: plugin as never } as never));
}

/**
 * Loads the translations of the active locale and follows later changes (another language
 * chosen, a language pack installed or removed). If the core cannot answer, the interface
 * stays in English.
 */
export async function loadTranslations(client: DfpClient): Promise<void> {
  client.subscribe("i18n/changed", () => {
    apply(client).catch((reason: unknown) => console.warn("reloading translations failed", reason));
  });
  await apply(client);
}

export default i18next;
