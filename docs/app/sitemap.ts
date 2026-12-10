import type { MetadataRoute } from "next";
import { getPlugins, topics } from "../lib/content";
import { locales, localized, siteUrl } from "../lib/site";

export const dynamic = "force-static";

export default async function sitemap(): Promise<MetadataRoute.Sitemap> {
  const plugins = await getPlugins();
  const paths = ["", "plugins", ...topics.map(({ id }) => `docs/${id}`), ...plugins.map(({ slug }) => `plugins/${slug}`)];
  return locales.flatMap((locale) => paths.map((path) => ({ url: `${siteUrl}${localized(locale, path)}` })));
}
