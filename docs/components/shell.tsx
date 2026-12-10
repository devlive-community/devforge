import Image from "next/image";
import Link from "next/link";
import { GitBranch, Search } from "lucide-react";
import type { ReactNode } from "react";
import mark from "../../frontend/app/public/devforge-mark.png";
import { localized, repository, ui, type Locale } from "../lib/site";

export function SiteShell({ locale, path = "", children }: { locale: Locale; path?: string; children: ReactNode }) {
  const t = ui[locale];
  const other = locale === "en" ? "zh-CN" : "en";
  return (
    <>
      <a className="skip-link" href="#main">{t.skip}</a>
      <header className="site-header">
        <div className="header-inner">
          <Link className="brand" href={localized(locale)} aria-label="DevForge">
            <Image src={mark} width={36} height={36} alt="" unoptimized />
            <span>DevForge</span>
          </Link>
          <nav className="primary-nav" aria-label={t.navigation}>
            <Link href={localized(locale, "docs/getting-started")} className={path.startsWith("docs") ? "active" : undefined}>{t.docs}</Link>
            <Link href={localized(locale, "plugins")} className={path.startsWith("plugins") ? "active" : undefined}>{t.plugins}</Link>
          </nav>
          <div className="header-tools">
            <Link className="header-search" href={localized(locale, "search")} aria-label={t.search}>
              <Search size={17} aria-hidden />
              <span>{t.search}</span>
            </Link>
            <Link className="language-link" href={localized(other, path)} hrefLang={other} lang={other}>{t.language}</Link>
            <a className="github-link" href={repository} aria-label="GitHub">
              <GitBranch size={20} aria-hidden />
            </a>
          </div>
        </div>
      </header>
      {children}
      <footer className="site-footer">
        <div className="page-width footer-inner">
          <Link className="brand" href={localized(locale)}>
            <Image src={mark} width={30} height={30} alt="" unoptimized />
            <span>DevForge</span>
          </Link>
          <a href={`${repository}/blob/dev/LICENSE`}>Apache-2.0</a>
          <a href={repository}>GitHub</a>
        </div>
      </footer>
    </>
  );
}
