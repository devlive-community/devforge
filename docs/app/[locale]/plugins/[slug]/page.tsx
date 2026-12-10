import { notFound } from "next/navigation";
import { PluginDetail } from "../../../../components/plugins";
import { getPlugins } from "../../../../lib/content";
import { pageMetadata, requireLocale } from "../../../../lib/metadata";

export const dynamicParams = false;
type Props = { params: Promise<{ locale: string; slug: string }> };

export async function generateStaticParams() {
  return (await getPlugins()).map(({ slug }) => ({ slug }));
}

async function context({ params }: Props) {
  const values = await params;
  const locale = requireLocale(values.locale);
  const plugin = (await getPlugins()).find(({ slug }) => slug === values.slug);
  if (!plugin) notFound();
  return { locale, plugin };
}

export async function generateMetadata(props: Props) {
  const { locale, plugin } = await context(props);
  return pageMetadata(locale, plugin.name[locale], `plugins/${plugin.slug}`, plugin.description[locale]);
}

export default async function Page(props: Props) {
  const { locale, plugin } = await context(props);
  return <PluginDetail locale={locale} plugin={plugin} />;
}
