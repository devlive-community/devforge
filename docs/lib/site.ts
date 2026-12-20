export const siteUrl = "https://devforge.devlive.org";
export const repository = "https://github.com/devlive-community/devforge";
export const sourceTree = `${repository}/tree/dev`;
export const sourceFile = `${repository}/blob/dev`;
export const locales = ["zh-CN", "en"] as const;
export type Locale = (typeof locales)[number];

export function isLocale(value: string): value is Locale {
  return locales.some((locale) => locale === value);
}

export function localized(locale: Locale, path = "") {
  if (!path) return locale === "zh-CN" ? "/" : "/en/";
  return `/${locale}/${path}/`;
}

export const ui = {
  "zh-CN": {
    home: "首页",
    docs: "文档",
    plugins: "插件",
    search: "搜索",
    repository: "源码",
    language: "English",
    navigation: "文档导航",
    onThisPage: "本页目录",
    editSource: "查看文档源码",
    skip: "跳转到正文",
    description: "DevForge 是以 Rust 为内核的跨平台 IDE。浏览使用指南、Java 开发流程、工具链和内置插件。",
    sections: { start: "快速开始", use: "使用 DevForge", develop: "插件开发", extend: "参与贡献" },
  },
  en: {
    home: "Home",
    docs: "Documentation",
    plugins: "Plugins",
    search: "Search",
    repository: "Source",
    language: "简体中文",
    navigation: "Documentation navigation",
    onThisPage: "On this page",
    editSource: "View document source",
    skip: "Skip to content",
    description: "DevForge is a cross-platform IDE with a Rust core. Explore the workbench, Java workflows, toolchains, and bundled plugins.",
    sections: { start: "Get started", use: "Use DevForge", develop: "Plugin development", extend: "Contribute" },
  },
} as const;

export const categories = ["java", "toolchains", "workspace", "appearance"] as const;
export type Category = (typeof categories)[number];
export const categoryLabels = {
  "zh-CN": { java: "Java 开发", toolchains: "工具链与构建", workspace: "工作区", appearance: "语言与外观" },
  en: { java: "Java development", toolchains: "Toolchains & builds", workspace: "Workspace", appearance: "Language & appearance" },
} as const;

export function pluginKind(plugin: { kind: string; runtime?: string }, locale: Locale) {
  if (plugin.runtime === "process") return locale === "en" ? "Process" : "独立进程";
  if (plugin.runtime === "wasm") return "WebAssembly";
  if (plugin.runtime === "native") return locale === "en" ? "Native" : "原生运行时";
  if (plugin.kind === "pack") return locale === "en" ? "Pack" : "插件包";
  if (plugin.kind === "language-pack") return locale === "en" ? "Language pack" : "语言包";
  return locale === "en" ? "Declarative" : "声明式";
}

export interface SearchEntry {
  title: string;
  description: string;
  href: string;
  kind: "docs" | "plugins";
  text: string;
}
