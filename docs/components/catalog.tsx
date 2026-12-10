"use client";

import Link from "next/link";
import { Search } from "lucide-react";
import { useState } from "react";
import type { Plugin } from "../lib/content";
import { categories, categoryLabels, localized, pluginKind, type Category, type Locale } from "../lib/site";

export function Catalog({ plugins, locale }: { plugins: Plugin[]; locale: Locale }) {
  const [query, setQuery] = useState("");
  const [category, setCategory] = useState<Category | "all">("all");
  const en = locale === "en";
  const term = query.trim().normalize("NFKC").toLowerCase();
  const visible = plugins.filter((plugin) =>
    (category === "all" || plugin.category === category)
    && [plugin.name[locale], plugin.name.en, plugin.id, plugin.description[locale]].some((value) =>
      value.normalize("NFKC").toLowerCase().includes(term),
    ),
  );

  return (
    <>
      <label className="filter-input">
        <Search size={19} aria-hidden />
        <input type="search" placeholder={en ? "Find a plugin…" : "搜索插件…"} value={query} onChange={(event) => setQuery(event.target.value)} />
        <span className="sr-only">{en ? "Find a plugin" : "搜索插件"}</span>
      </label>
      <div className="filter-buttons" role="group" aria-label={en ? "Plugin category" : "插件分类"}>
        {(["all", ...categories] as const).map((key) => (
          <button key={key} type="button" aria-pressed={category === key} onClick={() => setCategory(key)}>
            {key === "all" ? (en ? "All plugins" : "全部插件") : categoryLabels[locale][key]}
          </button>
        ))}
      </div>
      <p className="result-count" aria-live="polite">{en ? `${visible.length} results` : `${visible.length} 个结果`}</p>
      <div className="catalog-grid">
        {visible.map((plugin) => (
          <Link key={plugin.id} href={localized(locale, `plugins/${plugin.slug}`)} className="catalog-card">
            <div className="catalog-meta"><span>{pluginKind(plugin, locale)}</span><span>v{plugin.version}</span></div>
            <h2>{plugin.name[locale]}</h2>
            <p>{plugin.description[locale]}</p>
          </Link>
        ))}
      </div>
    </>
  );
}
