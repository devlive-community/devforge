import Link from "next/link";
import { ArrowRight, BookOpen, Boxes, Braces, Layers, Terminal } from "lucide-react";
import { getPlugins } from "../lib/content";
import { localized, type Locale } from "../lib/site";
import { SiteShell } from "./shell";

const copy = {
  "zh-CN": {
    title: "DevForge 文档",
    lead: "在同一个跨平台 IDE 中打开项目、编辑代码、运行和调试。这里有从源码开始的指南，以及 Java 工具链和插件的参考。",
    start: "开始使用",
    catalog: "浏览内置插件",
    preview: "Java 开发插件包",
    previewText: "在同一个包中选择 Java 运行时、构建工具、调试与测试。",
    topics: "按任务查找指南",
    cards: [
      ["项目与工作台", "打开本地项目，管理文件、分栏、终端与后台任务。"],
      ["Java 开发", "配置 JDK，导入 Maven 或 Gradle，并运行和测试项目。"],
      ["开发插件", "从清单和运行时开始，声明能力并构建 .dfp 包。"],
    ],
    plugins: "应用随附的插件",
    list: "查看全部插件",
  },
  en: {
    title: "DevForge documentation",
    lead: "Open, edit, run, and debug projects in one cross-platform IDE. Build from source, explore the Java toolchain, or extend the workbench with plugins.",
    start: "Get started",
    catalog: "Browse bundled plugins",
    preview: "Java Development Pack",
    previewText: "Choose a Java runtime, build tools, debugging, and testing in one pack.",
    topics: "Find a guide by task",
    cards: [
      ["Projects and workbench", "Open a local project and work with files, split panes, the terminal, and tasks."],
      ["Java development", "Set up a JDK, import Maven or Gradle, and run or test a project."],
      ["Build a plugin", "Start from a manifest, declare contributions, and package a .dfp file."],
    ],
    plugins: "Plugins shipped with DevForge",
    list: "View all plugins",
  },
} as const;

const taskCards = [
  { topic: "workbench", Icon: Layers, color: "blue" },
  { topic: "java", Icon: Terminal, color: "teal" },
  { topic: "plugin-development", Icon: Braces, color: "violet" },
] as const;

const featured = ["pack-java", "maven", "gradle", "terminal"];

export async function Home({ locale }: { locale: Locale }) {
  const t = copy[locale];
  const plugins = await getPlugins();
  const choices = featured.map((slug) => plugins.find((plugin) => plugin.slug === slug)).filter((plugin) => plugin !== undefined);
  const pack = plugins.find((plugin) => plugin.slug === "pack-java");

  return (
    <SiteShell locale={locale}>
      <main id="main">
        <section className="hero">
          <div className="page-width hero-inner">
            <div>
              <h1>{t.title}</h1>
              <p className="hero-lead">{t.lead}</p>
              <div className="hero-actions">
                <Link className="button button-primary" href={localized(locale, "docs/getting-started")}>
                  <BookOpen size={17} aria-hidden />{t.start}
                </Link>
                <Link className="button button-secondary" href={localized(locale, "plugins")}>
                  <Boxes size={17} aria-hidden />{t.catalog}
                </Link>
              </div>
            </div>
            {pack && (
              <Link className="pack-preview" href={localized(locale, "plugins/pack-java")}>
                <div className="pack-tab"><Boxes size={17} aria-hidden />{t.preview}</div>
                <p>{t.previewText}</p>
                <div className="pack-members">
                  {pack.members.map(({ id, optional }) => {
                    const member = plugins.find((plugin) => plugin.id === id);
                    return <span key={id} className={optional ? "optional" : undefined}>{member?.name[locale] ?? id}</span>;
                  })}
                </div>
                <code>plugins/pack-java/plugin.toml</code>
              </Link>
            )}
          </div>
        </section>
        <section className="page-width home-section">
          <h2>{t.topics}</h2>
          <div className="task-grid">
            {taskCards.map(({ topic, Icon, color }, index) => (
              <Link className="task-card" key={topic} href={localized(locale, `docs/${topic}`)}>
                <span className={`task-icon ${color}`}><Icon size={20} aria-hidden /></span>
                <h3>{t.cards[index][0]}</h3>
                <p>{t.cards[index][1]}</p>
              </Link>
            ))}
          </div>
        </section>
        <section className="page-width home-section featured-section">
          <div className="section-heading">
            <h2>{t.plugins}</h2>
            <Link className="text-link" href={localized(locale, "plugins")}>{t.list}<ArrowRight size={16} aria-hidden /></Link>
          </div>
          <div className="featured-grid">
            {choices.map((plugin) => (
              <Link key={plugin.id} href={localized(locale, `plugins/${plugin.slug}`)}>
                <strong>{plugin.name[locale]}</strong>
                <p>{plugin.description[locale]}</p>
              </Link>
            ))}
          </div>
        </section>
      </main>
    </SiteShell>
  );
}
