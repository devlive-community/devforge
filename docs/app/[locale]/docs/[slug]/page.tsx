import { notFound } from "next/navigation";
import { Document } from "../../../../components/document";
import { getTopic, topics } from "../../../../lib/content";
import { pageMetadata, requireLocale } from "../../../../lib/metadata";

export const dynamicParams = false;
type Props = { params: Promise<{ locale: string; slug: string }> };

export function generateStaticParams() {
  return topics.map(({ id }) => ({ slug: id }));
}

async function context({ params }: Props) {
  const values = await params;
  const locale = requireLocale(values.locale);
  const topic = getTopic(values.slug);
  if (!topic) notFound();
  return { locale, topic };
}

export async function generateMetadata(props: Props) {
  const { locale, topic } = await context(props);
  return pageMetadata(locale, topic.title[locale], `docs/${topic.id}`, topic.description[locale]);
}

export default async function Page(props: Props) {
  const { locale, topic } = await context(props);
  return <Document locale={locale} topic={topic} />;
}
