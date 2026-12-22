// Translations. English ships with the app; every other language comes from language pack
// plugins, merged by the core (crates/app/devforge-desktop/src/i18n.rs). Messages use ICU
// MessageFormat.
import type { DfpClient } from "@devforge/protocol";
import i18next from "i18next";
import ICU from "i18next-icu";
import { initReactI18next } from "react-i18next";

import en from "./locales/en.json";
import { unflatten } from "./messages.ts";
import { Namespaces } from "./namespaces.ts";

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

/**
 * Stores the messages of `plugin` in `locale`. The platform's are nested, as its own English
 * file is. A plugin's stay flat and are looked up by their whole key (see {@link pluginText}): its
 * keys may be both a message and the start of others (`task.install`, `task.install.download`),
 * which no nesting can hold.
 */
async function loadBundle(client: DfpClient, plugin: string, locale: string): Promise<void> {
  const bundle = await client.request<Bundle>("i18n/bundle", { plugin, locale });
  const messages = plugin === PLATFORM ? unflatten(bundle.messages) : bundle.messages;
  i18next.addResourceBundle(locale, plugin, messages, true, true);
}

/** Plugins whose messages the page uses, besides the platform's. */
let namespaces: Namespaces | undefined;

function namespacesOf(client: DfpClient): Namespaces {
  namespaces ??= new Namespaces({
    load: (plugin, locale) => loadBundle(client, plugin, locale),
    shown: () => i18next.language,
    show: async (locale) => {
      await i18next.changeLanguage(locale);
      document.documentElement.lang = locale;
    },
  });
  return namespaces;
}

/** Shows the interface in the core's active locale. */
async function apply(client: DfpClient): Promise<void> {
  const state = await client.request<I18nState>("i18n/state");
  // English platform messages ship with the page; everything else comes from the core.
  await namespacesOf(client).change(state.locale, state.locale === SOURCE_LOCALE ? [] : [PLATFORM]);
}

/** Loads the messages of plugins the page starts to show; known ones are skipped. */
export async function loadNamespaces(client: DfpClient, plugins: string[]): Promise<void> {
  await namespacesOf(client).add(plugins.filter((plugin) => plugin !== PLATFORM));
}

/** Translates `key` in the messages of `plugin`. */
export function pluginText(plugin: string, key: string, params: Record<string, unknown> = {}): string {
  const options = plugin === PLATFORM ? { ...params, ns: plugin } : { ...params, ns: plugin, keySeparator: false };
  return String(i18next.t(key as never, options as never));
}

/** Whether `plugin` has a message `key`. */
export function hasPluginText(plugin: string, key: string): boolean {
  return i18next.exists(key, { ns: plugin, keySeparator: plugin === PLATFORM ? "." : false } as never);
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
