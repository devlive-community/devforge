import { Home } from "../../components/home";
import { pageMetadata, requireLocale } from "../../lib/metadata";

type Props = { params: Promise<{ locale: string }> };

export async function generateMetadata({ params }: Props) {
  const locale = requireLocale((await params).locale);
  return pageMetadata(locale, locale === "en" ? "DevForge documentation" : "DevForge 文档");
}

export default async function Page({ params }: Props) {
  return <Home locale={requireLocale((await params).locale)} />;
}
