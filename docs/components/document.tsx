import { ArrowLeft, ArrowRight, FileCode } from "lucide-react";
import Link from "next/link";
import Markdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { getDocument, sourceOf, topics, type Topic } from "../lib/content";
import { localized, sourceFile, ui, type Locale } from "../lib/site";
import { SiteShell } from "./shell";

const sections = ["start", "use", "develop", "extend"] as const;

function anchor(text: string) {
  return text.trim().toLowerCase().replace(/[^\p{Letter}\p{Number}\s-]/gu, "").replace(/\s+/g, "-");
}

function Navigation({ locale, active }: { locale: Locale; active: Topic["id"] }) {
  return (
    <nav className="guide-nav" aria-label={ui[locale].navigation}>
      {sections.map((section) => (
        <div key={section}>
          <h2>{ui[locale].sections[section]}</h2>
          {topics.filter((topic) => topic.section === section).map((topic) => (
            <Link href={localized(locale, `docs/${topic.id}`)} aria-current={active === topic.id ? "page" : undefined} key={topic.id}>
              {topic.title[locale]}
            </Link>
          ))}
        </div>
      ))}
    </nav>
  );
}

export async function Document({ locale, topic }: { locale: Locale; topic: Topic }) {
  const t = ui[locale];
  const body = await getDocument(locale, topic.id);
  const sections = [...body.matchAll(/^## (.+)$/gm)].map((match) => match[1]);
  const index = topics.findIndex((entry) => entry.id === topic.id);
  const previous = topics[index - 1];
  const next = topics[index + 1];

  return (
    <SiteShell locale={locale} path={`docs/${topic.id}`}>
      <div className="page-width guide-layout">
        <details className="mobile-guide">
          <summary>{t.navigation}</summary>
          <Navigation locale={locale} active={topic.id} />
        </details>
        <aside className="guide-sidebar">
          <Navigation locale={locale} active={topic.id} />
        </aside>
        <main id="main" className="guide-main">
          <div className="guide-section">{t.sections[topic.section]}</div>
          <h1>{topic.title[locale]}</h1>
          <p className="page-lead">{topic.description[locale]}</p>
          <article className="prose">
            <Markdown
              remarkPlugins={[remarkGfm]}
              components={{
                h2: ({ children }) => <h2 id={anchor(String(children))}>{children}</h2>,
                h3: ({ children }) => <h3 id={anchor(String(children))}>{children}</h3>,
                table: ({ children }) => <div className="table-scroll"><table>{children}</table></div>,
                a: ({ href, children }) => href?.startsWith("/")
                  ? <Link href={href}>{children}</Link>
                  : <a href={href}>{children}</a>,
              }}
            >
              {body}
            </Markdown>
          </article>
          <a className="source-link" href={`${sourceFile}/${sourceOf(locale, topic)}`}>
            <FileCode size={16} aria-hidden />{t.editSource}
          </a>
          <nav className="page-links" aria-label={t.navigation}>
            {previous && (
              <Link href={localized(locale, `docs/${previous.id}`)}><ArrowLeft size={16} aria-hidden />{previous.title[locale]}</Link>
            )}
            {next && (
              <Link href={localized(locale, `docs/${next.id}`)}>{next.title[locale]}<ArrowRight size={16} aria-hidden /></Link>
            )}
          </nav>
        </main>
        {sections.length > 0 && (
          <aside className="guide-toc">
            <nav aria-label={t.onThisPage}>
              <h2>{t.onThisPage}</h2>
              {sections.map((section) => <a key={section} href={`#${anchor(section)}`}>{section}</a>)}
            </nav>
          </aside>
        )}
      </div>
    </SiteShell>
  );
}
