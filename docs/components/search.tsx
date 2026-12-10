"use client";

import { Search } from "lucide-react";
import Link from "next/link";
import { useState } from "react";
import { ui, type Locale, type SearchEntry } from "../lib/site";

const normalize = (value: string) => value.normalize("NFKC").toLowerCase();

export function SearchResults({ locale, entries }: { locale: Locale; entries: SearchEntry[] }) {
  const en = locale === "en";
  const [query, setQuery] = useState("");
  const terms = normalize(query).trim().split(/\s+/).filter(Boolean);
  const matches = entries.map((entry) => {
    const title = normalize(entry.title);
    const summary = normalize(entry.description);
    const body = normalize(entry.text);
    const score = terms.map((term) => title.includes(term) ? 4 : summary.includes(term) ? 2 : body.includes(term) ? 1 : 0);
    return { entry, score: score.every(Boolean) ? score.reduce<number>((sum, hit) => sum + hit, 0) : -1 };
  }).filter(({ score }) => score >= 0).sort((a, b) => b.score - a.score);
  const visible = terms.length ? matches : matches.slice(0, 6);
  return (
    <>
      <label className="filter-input">
        <Search size={19} aria-hidden />
        <input type="search" value={query} onChange={(event) => setQuery(event.target.value)} placeholder={en ? "Find a guide or plugin…" : "搜索指南或插件…"} autoComplete="off" />
        <span className="sr-only">{ui[locale].search}</span>
      </label>
      <p className="result-count" aria-live="polite">
        {terms.length ? (en ? `${matches.length} results` : `${matches.length} 个结果`) : (en ? "Popular guides" : "常用指南")}
      </p>
      <ul className="search-list">
        {visible.map(({ entry }) => (
          <li key={entry.href}>
            <Link href={entry.href}>
              <span className="result-kind">{ui[locale][entry.kind]}</span>
              <strong>{entry.title}</strong>
              <p>{entry.description}</p>
            </Link>
          </li>
        ))}
      </ul>
    </>
  );
}
