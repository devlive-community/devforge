import { SearchResults } from "../../../components/search";
import { SiteShell } from "../../../components/shell";
import { getSearchEntries } from "../../../lib/content";
import { pageMetadata, requireLocale } from "../../../lib/metadata";
import { ui } from "../../../lib/site";

type Props = { params: Promise<{ locale: string }> };

export async function generateMetadata({ params }: Props) {
  const locale = requireLocale((await params).locale);
  return pageMetadata(locale, ui[locale].search, "search");
}

export default async function Page({ params }: Props) {
  const locale = requireLocale((await params).locale);
  return (
    <SiteShell locale={locale} path="search">
      <main id="main" className="page-width search-page">
        <h1>{ui[locale].search}</h1>
        <SearchResults locale={locale} entries={await getSearchEntries(locale)} />
      </main>
    </SiteShell>
  );
}
