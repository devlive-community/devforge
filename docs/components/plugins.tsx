import { FileCode, Layers } from "lucide-react";
import Link from "next/link";
import type { ReactNode } from "react";
import { getPlugins, getTopic, type Plugin } from "../lib/content";
import { categoryLabels, localized, pluginKind, sourceFile, type Locale } from "../lib/site";
import { Catalog } from "./catalog";
import { SiteShell } from "./shell";

const copy = {
  "zh-CN": {
    title: "内置插件",
    intro: "目录由桌面应用的打包清单生成。展开插件可查看运行方式、版本要求、依赖和贡献的能力。",
    manifest: "查看清单",
    guide: "阅读使用指南",
    version: "版本",
    runtime: "运行方式",
    compatibility: "平台版本",
    license: "许可证",
    dependencies: "依赖",
    entries: "贡献的能力",
    members: "插件包成员",
    optional: "可选",
    transitional: "过渡组件",
  },
  en: {
    title: "Bundled plugins",
    intro: "This catalog is generated from the desktop bundle. Open a plugin to see its runtime, compatibility, dependencies, and contributions.",
    manifest: "View manifest",
    guide: "Read the guide",
    version: "Version",
    runtime: "Runtime",
    compatibility: "Platform version",
    license: "License",
    dependencies: "Dependencies",
    entries: "Contributions",
    members: "Pack members",
    optional: "Optional",
    transitional: "Transitional",
  },
} as const;

export async function PluginDirectory({ locale }: { locale: Locale }) {
  const t = copy[locale];
  return (
    <SiteShell locale={locale} path="plugins">
      <main id="main" className="page-width listing-page">
        <div className="page-intro">
          <h1>{t.title}</h1>
          <p className="page-lead">{t.intro}</p>
        </div>
        <Catalog locale={locale} plugins={await getPlugins()} />
      </main>
    </SiteShell>
  );
}

export async function PluginDetail({ locale, plugin }: { locale: Locale; plugin: Plugin }) {
  const t = copy[locale];
  const plugins = await getPlugins();
  const guide = getTopic(plugin.topic);

  function pluginName(id: string): ReactNode {
    const match = plugins.find((entry) => entry.id === id);
    return match ? <Link href={localized(locale, `plugins/${match.slug}`)}>{match.name[locale]}</Link> : <code>{id}</code>;
  }

  return (
    <SiteShell locale={locale} path={`plugins/${plugin.slug}`}>
      <main id="main" className="page-width plugin-detail">
        <div className="breadcrumb">
          <Link href={localized(locale, "plugins")}>{t.title}</Link>
          <span aria-hidden>/</span>
          <span>{categoryLabels[locale][plugin.category]}</span>
        </div>
        <h1>{plugin.name[locale]}</h1>
        <p className="page-lead">{plugin.description[locale]}</p>
        <code className="plugin-id">{plugin.id}</code>
        <div className="detail-actions">
          <a className="button button-secondary" href={`${sourceFile}/plugins/${plugin.slug}/plugin.toml`}><FileCode size={16} aria-hidden />{t.manifest}</a>
          {guide && <Link className="button button-secondary" href={localized(locale, `docs/${guide.id}`)}><Layers size={16} aria-hidden />{t.guide}</Link>}
        </div>
        <dl className="plugin-facts">
          <div><dt>{t.version}</dt><dd>{plugin.version}</dd></div>
          <div><dt>{t.runtime}</dt><dd>{pluginKind(plugin, locale)}</dd></div>
          <div><dt>{t.compatibility}</dt><dd><code>{plugin.compatibility}</code></dd></div>
          {plugin.license && <div><dt>{t.license}</dt><dd>{plugin.license}</dd></div>}
        </dl>
        {plugin.members.length > 0 && (
          <section className="detail-section">
            <h2>{t.members}</h2>
            <ul className="detail-list">
              {plugin.members.map((member) => (
                <li key={member.id}>
                  <div>{pluginName(member.id)}{member.optional && <span className="tag">{t.optional}</span>}
                    {member.transitional && <span className="tag">{t.transitional}</span>}</div>
                  <code>{member.version}</code>
                </li>
              ))}
            </ul>
          </section>
        )}
        {plugin.dependencies.length > 0 && (
          <section className="detail-section">
            <h2>{t.dependencies}</h2>
            <ul className="detail-list">
              {plugin.dependencies.map((dependency) => <li key={dependency.id}>{pluginName(dependency.id)}<code>{dependency.constraint}</code></li>)}
            </ul>
          </section>
        )}
        {plugin.contributions.length > 0 && (
          <section className="detail-section">
            <h2>{t.entries}</h2>
            <ul className="detail-list">
              {plugin.contributions.map((entry) => <li key={entry}><code>{entry}</code></li>)}
            </ul>
          </section>
        )}
      </main>
    </SiteShell>
  );
}
