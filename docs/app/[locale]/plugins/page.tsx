import { PluginDirectory } from "../../../components/plugins";
import { pageMetadata, requireLocale } from "../../../lib/metadata";

type Props = { params: Promise<{ locale: string }> };

export async function generateMetadata({ params }: Props) {
  const locale = requireLocale((await params).locale);
  return pageMetadata(locale, locale === "en" ? "Bundled plugins" : "内置插件", "plugins");
}

export default async function Page({ params }: Props) {
  return <PluginDirectory locale={requireLocale((await params).locale)} />;
}
