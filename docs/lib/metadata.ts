import type { Metadata } from "next";
import { isLocale, localized, siteUrl, ui, type Locale } from "./site";
import mark from "../../frontend/app/public/devforge-mark.png";
import { notFound } from "next/navigation";

export function requireLocale(value: string): Locale {
  if (!isLocale(value)) notFound();
  return value;
}

export const sharedMetadata: Metadata = {
  metadataBase: new URL(siteUrl),
  applicationName: "DevForge",
  icons: { icon: mark.src },
};

export function pageMetadata(locale: Locale, title: string, path = "", description: string = ui[locale].description): Metadata {
  return {
    title: path ? `${title} | DevForge` : title,
    description,
    alternates: {
      canonical: localized(locale, path),
      languages: { "zh-CN": localized("zh-CN", path), en: localized("en", path) },
    },
    openGraph: { title, description, url: localized(locale, path), siteName: "DevForge", type: "website" },
  };
}
