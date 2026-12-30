import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { cache } from "react";
import { parse } from "smol-toml";
import { withTables } from "./manifest";
import { apiReference, extensionPointReference } from "./reference";
import { localized, type Category, type Locale, type SearchEntry } from "./site";

const root = join(process.cwd(), "..");
const readText = (...path: string[]) => readFile(join(root, ...path), "utf8");

export const topics = [
  { id: "getting-started", section: "start", title: { "zh-CN": "快速上手", en: "Quickstart" }, description: { "zh-CN": "从源码启动 DevForge，打开第一个项目并装好开发环境。", en: "Build DevForge from source, open a project, and prepare a development environment." } },
  { id: "workbench", section: "use", title: { "zh-CN": "项目与工作台", en: "Projects and workbench" }, description: { "zh-CN": "管理最近项目、分栏、项目视图、终端以及后台任务。", en: "Work with recent projects, split panes, the project view, the terminal, and background tasks." } },
  { id: "editing", section: "use", title: { "zh-CN": "编辑、搜索与导航", en: "Editing, search, and navigation" }, description: { "zh-CN": "使用搜索、代码折叠、文件结构和语言服务。", en: "Use search, source folding, the file outline, and language services." } },
  { id: "java", section: "use", title: { "zh-CN": "Java 与构建工具", en: "Java and build tools" }, description: { "zh-CN": "配置 JDK、导入 Maven 或 Gradle 项目，并了解 Java 插件包。", en: "Configure a JDK, import Maven or Gradle projects, and understand the Java Development Pack." } },
  { id: "run-debug-test", section: "use", title: { "zh-CN": "运行、调试与测试", en: "Run, debug, and test" }, description: { "zh-CN": "创建运行配置、使用断点并查看 JUnit 测试树。", en: "Create run configurations, work with breakpoints, and inspect the JUnit test tree." } },
  { id: "toolchains", section: "use", title: { "zh-CN": "工具链与网络", en: "Toolchains and network" }, description: { "zh-CN": "检测或下载工具链，设置默认版本、下载镜像与代理。", en: "Detect or download toolchains, set defaults, and configure mirrors and proxies." } },
  { id: "plugins", section: "extend", title: { "zh-CN": "管理插件", en: "Manage plugins" }, description: { "zh-CN": "了解内置插件、插件包、语言包，以及本地安装和依赖确认。", en: "Understand bundled plugins, packs, language packs, local installation, and dependency review." } },
  { id: "plugin-development", section: "develop", title: { "zh-CN": "开发插件", en: "Build a plugin" }, description: { "zh-CN": "从清单开始，选择运行时、声明贡献并构建 .dfp 包。", en: "Start with a manifest, choose a runtime, declare contributions, and package a .dfp file." } },
  { id: "plugin-language", section: "develop", title: { "zh-CN": "开发语言插件", en: "Language plugins" }, description: { "zh-CN": "为一种语言提供着色、运行、测试、调试和补全，只写清单也可以运行和测试。", en: "Give a language colors, running, tests, debugging, and completion; a manifest alone can run and test." } },
  { id: "plugin-themes", section: "develop", title: { "zh-CN": "开发主题插件", en: "Theme plugins" }, description: { "zh-CN": "为工作台、编辑器和终端提供新的配色。", en: "Give the workbench, the editor, and the terminal new colors." } },
  { id: "plugin-icons", section: "develop", title: { "zh-CN": "开发图标插件", en: "Icon plugins" }, description: { "zh-CN": "为文件、文件夹以及类、方法等代码符号提供一套图标。", en: "Bring a set of icons for files, folders, and the symbols of code." } },
  { id: "plugin-keymaps", section: "develop", title: { "zh-CN": "开发快捷键插件", en: "Shortcut plugins" }, description: { "zh-CN": "为各操作提供另一套默认按键。", en: "Give the actions another set of default keys." } },
  { id: "plugin-manifest", section: "develop", title: { "zh-CN": "清单参考", en: "Manifest reference" }, description: { "zh-CN": "plugin.toml 的每个表与字段：身份、兼容性、依赖、权限、激活、贡献与资源。", en: "Every table and field of plugin.toml: identity, compatibility, dependencies, permissions, activation, contributions, and resources." } },
  { id: "plugin-ui", section: "develop", title: { "zh-CN": "界面、设置与消息", en: "UI, settings, and messages" }, description: { "zh-CN": "用动作、设置页、工具窗口、首次运行向导步骤和消息文件参与工作台。", en: "Take part in the workbench with actions, settings pages, tool windows, first-run steps, and message files." } },
  { id: "plugin-publishing", section: "develop", title: { "zh-CN": "打包、签名与发布", en: "Package, sign, and publish" }, description: { "zh-CN": "构建 .dfp 包、签名、校验，并通过插件仓库分发给用户。", en: "Build a .dfp package, sign and verify it, and offer it to users through a plugin repository." } },
  { id: "extension-points", section: "develop", generated: "crates", title: { "zh-CN": "扩展点参考", en: "Extension point reference" }, description: { "zh-CN": "每个扩展点的用途、每个字段的作用，以及插件代码要回答的方法。", en: "What each extension point is for, what every field does, and the methods a plugin’s code answers." } },
  { id: "api-reference", section: "develop", generated: "wit/platform", title: { "zh-CN": "API 参考", en: "API reference" }, description: { "zh-CN": "插件可调用的宿主接口，由 WIT 定义生成。", en: "The host interfaces plugins call, generated from the WIT definitions." } },
  { id: "architecture", section: "extend", title: { "zh-CN": "架构与贡献", en: "Architecture and contributing" }, description: { "zh-CN": "了解 Rust 内核、桌面前端、协议和仓库检查方式。", en: "Understand the Rust core, desktop frontend, protocol, and repository checks." } },
] as const;

export type Topic = (typeof topics)[number];
export const getTopic = (id: string) => topics.find((topic) => topic.id === id);
export const getDocument = cache((locale: Locale, id: Topic["id"]) => {
  if (id === "api-reference") return apiReference(locale);
  if (id === "extension-points") return extensionPointReference(locale);
  return readText("docs", "content", locale, `${id}.md`).then((text) => withTables(text, locale));
});

/** Where a topic's text comes from in the repository. */
export function sourceOf(locale: Locale, topic: Topic): string {
  return "generated" in topic ? topic.generated : `docs/content/${locale}/${topic.id}.md`;
}

type LocalizedText = Record<Locale, string>;
const pluginDescriptions: Record<string, { category: Category; description: LocalizedText; topic: Topic["id"] }> = {
  "pack-java": { category: "java", topic: "java", description: { "zh-CN": "用一个安装包选择 JVM、构建工具、调试器和测试运行器。", en: "Set up the JVM, build tools, debugger, and test runner together." } },
  java: { category: "java", topic: "editing", description: { "zh-CN": "解析 Java 源码，提供语法着色、语法错误、代码折叠、括号匹配、文件结构、面包屑、扩选和按代码风格格式化。", en: "Parse Java sources for syntax highlighting, syntax errors, code folding, bracket matching, the file structure, breadcrumbs, expanding selections, and formatting by a code style." } },
  "java-jdt": { category: "java", topic: "editing", description: { "zh-CN": "准备 JDT LS，为 Java 文件提供补全、悬停、跳转和诊断。", en: "Prepare JDT LS and provide completion, hover, definition lookup, and diagnostics for Java files." } },
  "java-debug": { category: "java", topic: "run-debug-test", description: { "zh-CN": "通过 Java 调试适配器连接调试会话，支持断点和单步执行。", en: "Connect Java debug sessions with a debug adapter for breakpoints and stepping." } },
  "java-test": { category: "java", topic: "run-debug-test", description: { "zh-CN": "运行 JUnit 测试，展示测试树，并支持重新运行选中的测试。", en: "Run JUnit tests, inspect the test tree, and rerun selected tests." } },
  jvm: { category: "java", topic: "java", description: { "zh-CN": "检测并下载 JDK，提供 Java 主类和可执行 JAR 的运行配置。", en: "Detect and download JDKs and contribute run configurations for Java main classes and executable JARs." } },
  "jvm-bridge": { category: "java", topic: "java", description: { "zh-CN": "管理插件所用的 Java 运行时和辅助进程，供语言服务和构建导入使用。", en: "Manage the Java runtime and sidecar processes used by language services and build importers." } },
  "jvm-repository": { category: "java", topic: "java", description: { "zh-CN": "索引本地 Maven 和 Gradle 构件，按需获取 Maven Central 源码包。", en: "Index local Maven and Gradle artifacts and fetch source JARs from Maven Central on demand." } },
  toolchains: { category: "toolchains", topic: "toolchains", description: { "zh-CN": "汇集工具提供者，检测、安装和管理每种工具的默认版本。", en: "Collect providers and detect, install, and configure the default version of each tool." } },
  maven: { category: "toolchains", topic: "java", description: { "zh-CN": "导入 POM、浏览模块和依赖，并在 Maven 工具窗口运行阶段与目标。", en: "Import POMs, browse modules and dependencies, and run phases and goals from the Maven tool window." } },
  gradle: { category: "toolchains", topic: "java", description: { "zh-CN": "检测 Gradle 版本，通过 Tooling API 在后台导入构建模型。", en: "Detect Gradle distributions and import build models in the background with the Tooling API." } },
  "project-view": { category: "workspace", topic: "workbench", description: { "zh-CN": "提供项目文件树，支持文件浏览、搜索和刷新。", en: "Provide a project tree for browsing, searching, and refreshing files." } },
  terminal: { category: "workspace", topic: "workbench", description: { "zh-CN": "在项目窗口里运行交互式终端会话。", en: "Run interactive terminal sessions from the project window." } },
  css: { category: "workspace", topic: "editing", description: { "zh-CN": "补全并说明 CSS、SCSS 和 Less 的属性、取值和变量，也用于页面和 Vue 组件里的样式。", en: "Complete and describe the properties, values, and variables of CSS, SCSS, and Less, also in the styles of pages and Vue components." } },
  spelling: { category: "workspace", topic: "editing", description: { "zh-CN": "检查注释、Markdown 和文本文件里的英文拼写。", en: "Check the spelling of English words in comments, Markdown, and text files." } },
  textmate: { category: "workspace", topic: "editing", description: { "zh-CN": "为编辑器提供 TextMate 语法规则与着色。", en: "Contribute TextMate grammars for editor syntax highlighting." } },
  xml: { category: "workspace", topic: "editing", description: { "zh-CN": "解析 XML 文件，提供语法着色、格式错误、代码折叠、标签配对、文件结构和扩选。", en: "Parse XML files for syntax highlighting, well-formedness problems, code folding, tag matching, the file outline, and expanding selections." } },
  properties: { category: "workspace", topic: "editing", description: { "zh-CN": "解析 .properties 文件，提供语法着色、注释块与续行值折叠、属性大纲、扩选，以及错误转义和重复键提示；并排编辑多语言文本。", en: "Parse .properties files for syntax highlighting, folding comment blocks and continued values, an outline of properties, expanding selections, and problems such as malformed escapes and repeated keys, and edit translations beside each other." } },
  fonts: { category: "workspace", topic: "editing", description: { "zh-CN": "用你输入的文字以多种字号展示字体文件，并列出它包含的全部字符和可变轴。", en: "Show font files as text of yours in several sizes, with every character they have and the axes they vary along." } },
  media: { category: "workspace", topic: "editing", description: { "zh-CN": "在标签页中播放音频和视频文件，并可将当前画面交给 Agent。", en: "Play sound and video files in a tab, and give the picture shown to the Agent." } },
  ci: { category: "workspace", topic: "editing", description: { "zh-CN": "为 GitHub Actions 与 GitLab CI 文件中引用的任务、步骤、阶段、输入和文件提供补全、检查、跳转和重命名。", en: "Complete, check, navigate, and rename the jobs, steps, stages, inputs, and files that GitHub Actions and GitLab CI files name." } },
  yaml: { category: "workspace", topic: "editing", description: { "zh-CN": "解析 YAML 文件，提供语法着色、语法错误、条目与块标量折叠、键和列表项的大纲、扩选，以及重复键和未定义锚点提示。", en: "Parse YAML files for syntax highlighting, syntax errors, folding entries and block scalars, an outline of keys and items, expanding selections, and problems such as repeated keys and aliases to no anchor." } },
  json: { category: "workspace", topic: "editing", description: { "zh-CN": "解析 JSON 文件，提供语法着色、语法错误、折叠、键的大纲、扩选、重复键提示，并按文件的 JSON Schema 校验内容。", en: "Parse JSON files for syntax highlighting, syntax errors, folding, an outline of keys, expanding selections, and repeated keys, and check their content against their JSON Schema." } },
  sql: { category: "workspace", topic: "editing", description: { "zh-CN": "解析 SQL 脚本，提供语法着色、折叠、建表语句和列的大纲、未闭合的字符串与括号提示，并根据项目里的脚本补全、跳转和悬停查看表与列。", en: "Parse SQL scripts for syntax highlighting, folding, an outline of tables and their columns, and unclosed strings and brackets, with completion, go to definition, and hover for the tables and columns the project’s scripts create." } },
  javascript: { category: "workspace", topic: "editing", description: { "zh-CN": "通过 TypeScript 语言服务器为 JavaScript 和 TypeScript 提供补全、错误、跳转、查找用法和重命名，并运行 package.json 脚本和单个文件。", en: "Complete, check, navigate, and rename JavaScript and TypeScript through TypeScript’s language server, and run package.json scripts and single files." } },
  kotlin: { category: "workspace", topic: "run-debug-test", description: { "zh-CN": "运行和调试 Kotlin 的 main 函数与 JUnit 测试，并可接入本机已安装的 Kotlin 语言服务器。", en: "Run and debug Kotlin main functions and JUnit tests, and use a Kotlin language server installed on this computer." } },
  python: { category: "workspace", topic: "run-debug-test", description: { "zh-CN": "通过 Pyright 为 Python 提供补全、错误、跳转和重命名，并运行和调试程序、pytest 与 unittest 测试。", en: "Complete, check, navigate, and rename Python with Pyright, and run and debug programs and pytest or unittest tests." } },
  go: { category: "workspace", topic: "run-debug-test", description: { "zh-CN": "通过 gopls 为 Go 提供补全、错误、跳转和重命名，并运行程序和测试，用 Delve 调试。", en: "Complete, check, navigate, and rename Go with gopls, run programs and tests, and debug them with Delve." } },
  dockerfile: { category: "workspace", topic: "editing", description: { "zh-CN": "解析 Dockerfile，提供语法着色、折叠、构建阶段大纲和写法错误提示，并补全指令、选项、阶段与变量，支持跳转、查找用法和悬停。", en: "Parse Dockerfiles for syntax highlighting, folding, an outline of build stages, and mistakes, with completion of instructions, options, stages, and variables, go to definition, find usages, and hover." } },
  shell: { category: "workspace", topic: "editing", description: { "zh-CN": "为 Shell 脚本和 .env 文件提供着色、大纲、写法错误提示、补全与跳转，显示 ShellCheck 发现的问题，并运行脚本。", en: "Highlight, outline, check, complete, and navigate shell scripts and .env files, show what ShellCheck finds, and run scripts." } },
  nginx: { category: "workspace", topic: "editing", description: { "zh-CN": "为 Nginx 配置提供着色、大纲、写法错误提示，并补全指令、变量和 upstream，支持跳转。", en: "Highlight, outline, and check Nginx configurations, with completion of directives, variables, and upstreams, and go to definition." } },
  "dev-tools": { category: "workspace", topic: "editing", description: { "zh-CN": "用 JSON 生成 Java 类或 TypeScript 接口，测试正则表达式，转换 Base64、时间戳、哈希值等。", en: "Makes Java classes or TypeScript interfaces from JSON, tries regular expressions, and converts Base64, timestamps, hashes, and more." } },
  pdf: { category: "workspace", topic: "editing", description: { "zh-CN": "按页显示 PDF 文档，支持查找和目录，并让 AI 读取其中的文字。", en: "Shows PDF documents page by page with search and their contents, and lets the AI read their text." } },
  office: { category: "workspace", topic: "editing", description: { "zh-CN": "查看 Word、Excel 和 PowerPoint 文档，支持查找，并让 AI 读取其中的文字。", en: "Shows Word, Excel and PowerPoint documents with search, and lets the AI read their text." } },
  archive: { category: "workspace", topic: "editing", description: { "zh-CN": "列出 ZIP 和 JAR 压缩包中的文件，可直接打开，并让 AI 读取。", en: "Lists the files in ZIP and JAR archives, opens them, and lets the AI read them." } },
  "project-insight": { category: "workspace", topic: "editing", description: { "zh-CN": "按语言和文件夹统计代码行数，列出依赖的许可证，并找出互相循环依赖的包。", en: "Counts lines of code by language and folder, lists the licenses of dependencies, and finds packages that depend on each other in a circle." } },
  "theme-high-contrast": { category: "appearance", topic: "workbench", description: { "zh-CN": "提供使用平台主题色值的高对比度主题。", en: "Provide a high-contrast theme using the platform’s theme tokens." } },
  "lang-pack-zh-cn": { category: "appearance", topic: "plugins", description: { "zh-CN": "为平台和受支持的内置插件提供简体中文界面。", en: "Translate the platform and supported bundled plugins into Simplified Chinese." } },
};

interface Manifest {
  plugin: { id: string; name: string; version: string; license?: string; kind?: string; runtime?: string };
  compatibility: { platform: string };
  dependencies?: Record<string, string>;
  extensions?: Record<string, unknown>;
  services?: { interface: string }[];
  "extension-points"?: { name: string }[];
  pack?: { members: { id: string; version: string; optional?: boolean; transitional?: boolean }[] };
  "language-pack"?: { targets: { plugin: string; file: string }[] };
}

export interface Plugin {
  slug: string;
  id: string;
  name: LocalizedText;
  description: LocalizedText;
  category: Category;
  topic: Topic["id"];
  version: string;
  license?: string;
  compatibility: string;
  kind: string;
  runtime?: string;
  dependencies: { id: string; constraint: string }[];
  contributions: string[];
  members: NonNullable<Manifest["pack"]>["members"];
}

async function getManifest(slug: string): Promise<Manifest> {
  return parse(await readText("plugins", slug, "plugin.toml")) as unknown as Manifest;
}

export const getPlugins = cache(async (): Promise<Plugin[]> => {
  const [bundled, zhPack] = await Promise.all([
    readText("crates", "app", "devforge-desktop", "bundled-plugins.toml"),
    getManifest("lang-pack-zh-cn"),
  ]);
  const slugs = parse(bundled).plugins;
  if (!Array.isArray(slugs) || !slugs.every((slug): slug is string => typeof slug === "string")) {
    throw new Error("bundled-plugins.toml must contain a list of plugin folders");
  }
  const targets = new Map(zhPack["language-pack"]?.targets.map(({ plugin, file }) => [plugin, file]));
  return Promise.all(slugs.map(async (slug) => {
    const manifest = await getManifest(slug);
    const { plugin } = manifest;
    const translation = targets.get(plugin.id);
    const localizedFile = slug === "lang-pack-zh-cn" ? "locales/zh-CN.json" : translation;
    const [english, chinese] = await Promise.all([
      readText("plugins", slug, "locales", "en.json"),
      localizedFile ? readText("plugins", "lang-pack-zh-cn", localizedFile) : "{}",
    ]);
    const en = (JSON.parse(english) as Record<string, string>)[plugin.name] ?? plugin.id;
    const definition = pluginDescriptions[slug] ?? {
      category: "workspace", topic: "plugins",
      description: { "zh-CN": "随 DevForge 桌面应用打包的插件。", en: "A plugin shipped with the DevForge desktop application." },
    };
    return {
      slug, id: plugin.id, version: plugin.version, license: plugin.license,
      kind: plugin.kind ?? "plugin", runtime: plugin.runtime, compatibility: manifest.compatibility.platform,
      name: { en, "zh-CN": (JSON.parse(chinese) as Record<string, string>)[plugin.name] ?? en },
      ...definition,
      dependencies: Object.entries(manifest.dependencies ?? {}).map(([id, constraint]) => ({ id, constraint })),
      contributions: [
        ...Object.keys(manifest.extensions ?? {}),
        ...(manifest["extension-points"] ?? []).map((point) => point.name),
        ...(manifest.services ?? []).map((service) => service.interface),
      ],
      members: manifest.pack?.members.map(({ id, version, optional, transitional }) => ({
        id, version, optional, transitional,
      })) ?? [],
    };
  }));
});

export async function getSearchEntries(locale: Locale): Promise<SearchEntry[]> {
  const [articles, plugins] = await Promise.all([
    Promise.all(topics.map(async (topic): Promise<SearchEntry> => ({
      title: topic.title[locale], description: topic.description[locale],
      href: localized(locale, `docs/${topic.id}`), kind: "docs",
      text: await getDocument(locale, topic.id),
    }))),
    getPlugins(),
  ]);
  return [...articles, ...plugins.map((plugin): SearchEntry => ({
    title: plugin.name[locale], description: plugin.description[locale], kind: "plugins",
    href: localized(locale, `plugins/${plugin.slug}`),
    text: [plugin.id, plugin.runtime, ...plugin.contributions].join(" "),
  }))];
}
