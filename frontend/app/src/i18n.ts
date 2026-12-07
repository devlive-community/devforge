// Translations. English ships with the app; other languages come from language pack plugins.
import i18next from "i18next";
import { initReactI18next } from "react-i18next";

import en from "./locales/en.json";

export const resources = { en: { translation: en } } as const;

declare module "i18next" {
  interface CustomTypeOptions {
    resources: (typeof resources)["en"];
  }
}

void i18next.use(initReactI18next).init({
  lng: "en",
  fallbackLng: "en",
  resources,
  interpolation: { escapeValue: false },
});

export default i18next;
