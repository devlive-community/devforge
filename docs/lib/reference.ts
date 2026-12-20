import { readdir, readFile } from "node:fs/promises";
import { join, relative } from "node:path";
import { cache } from "react";
import { parse } from "smol-toml";
import { sourceFile, type Locale } from "./site";

const root = join(process.cwd(), "..");
const read = (path: string) => readFile(join(root, path), "utf8");

async function files(dir: string, test: (name: string) => boolean): Promise<string[]> {
  const entries = await readdir(join(root, dir), { recursive: true, withFileTypes: true });
  return entries
    .filter((entry) => entry.isFile() && test(entry.name))
    .map((entry) => relative(root, join(entry.parentPath, entry.name)))
    .filter((path) => !path.split("/").some((part) => part === "target" || part === "node_modules"))
    .sort();
}

/** `///` lines just above `line`, without the markers. */
function docAbove(lines: string[], line: number): string {
  const doc: string[] = [];
  for (let i = line - 1; i >= 0; i -= 1) {
    const match = /^\s*\/\/\/ ?(.*)$/.exec(lines[i] ?? "");
    if (!match) break;
    doc.unshift(match[1] ?? "");
  }
  return doc.join("\n").trim();
}

interface WitItem {
  kind: "interface" | "world";
  name: string;
  file: string;
  doc: string;
  body: string;
}

/** The interfaces and worlds of the platform's WIT package, in file order. */
const witItems = cache(async (): Promise<{ package: string; items: WitItem[] }> => {
  let name = "";
  const items: WitItem[] = [];
  for (const file of await files("wit", (n) => n.endsWith(".wit"))) {
    const lines = (await read(file)).split("\n");
    for (let i = 0; i < lines.length; i += 1) {
      const line = lines[i] ?? "";
      const pkg = /^package\s+([^;]+);/.exec(line);
      if (pkg?.[1]) name = pkg[1];
      const head = /^(interface|world)\s+([\w-]+)\s*\{/.exec(line);
      if (!head?.[1] || !head[2]) continue;
      let depth = 0;
      const body: string[] = [];
      for (let j = i; j < lines.length; j += 1) {
        const text = lines[j] ?? "";
        body.push(text);
        depth += (text.match(/\{/g)?.length ?? 0) - (text.match(/\}/g)?.length ?? 0);
        if (depth === 0) {
          i = j;
          break;
        }
      }
      items.push({ kind: head[1] as WitItem["kind"], name: head[2], file, doc: docAbove(lines, i - body.length + 1), body: body.join("\n") });
    }
  }
  return { package: name, items };
});

const apiIntro = {
  en: (pkg: string) =>
    `Generated from the WIT package \`${pkg}\` in \`wit/platform\`. WebAssembly plugins import these interfaces; process plugins reach the same capabilities through the process SDK. Each call is checked against the permissions the manifest declares.`,
  "zh-CN": (pkg: string) =>
    `本页由 \`wit/platform\` 中的 WIT 包 \`${pkg}\` 自动生成。WebAssembly 插件导入这些接口；进程插件通过进程 SDK 使用同样的能力。每次调用都会按清单声明的权限检查。下方的说明取自 WIT 源码注释（英文）。`,
};

/** The API reference: every interface and world of the WIT package. */
export const apiReference = cache(async (locale: Locale): Promise<string> => {
  const { package: pkg, items } = await witItems();
  const parts = [apiIntro[locale](pkg)];
  for (const item of items) {
    parts.push(
      `## ${item.name}`,
      `${item.kind === "world" ? "World" : "Interface"} · [${item.file}](${sourceFile}/${item.file})`,
      ...(item.doc ? [item.doc] : []),
      "```wit\n" + item.body + "\n```",
    );
  }
  return parts.join("\n\n") + "\n";
});

interface PointDoc {
  id: string;
  name: string;
  file: string;
  doc: string;
  example: string | null;
}

/** The module documentation (`//!`) of a Rust file. */
function moduleDoc(text: string): string {
  return text
    .split("\n")
    .filter((line) => /^\s*\/\/!/.test(line))
    .map((line) => line.replace(/^\s*\/\/! ?/, ""))
    .join("\n");
}

/** The first paragraph of `doc` outside code blocks. */
function firstParagraph(doc: string): string {
  return doc.split(/\n\s*\n/).find((part) => part.trim() && !part.trim().startsWith("```"))?.trim().replace(/\n/g, " ") ?? "";
}

/** The platform's extension points, read from the `*_POINT` constants of the Rust sources. */
const platformPoints = cache(async (): Promise<PointDoc[]> => {
  const found = new Map<string, PointDoc>();
  for (const file of await files("crates", (n) => n.endsWith(".rs") && !n.endsWith("_test.rs"))) {
    const text = await read(file);
    if (!text.includes("_POINT: &str = \"org.devlive.devforge.platform.")) continue;
    const lines = text.split("\n");
    const module = moduleDoc(text);
    lines.forEach((line, index) => {
      const match = /pub const \w+_POINT: &str = "(org\.devlive\.devforge\.platform\.([\w-]+))";/.exec(line);
      if (!match?.[1] || !match[2]) return;
      const example = [...module.matchAll(/```toml\n([\s\S]*?)```/g)].map((m) => m[1] ?? "").find((block) => block.includes(match[1] ?? "")) ?? null;
      const doc = docAbove(lines, index) || firstParagraph(module);
      const previous = found.get(match[1]);
      // A point the desktop app defines is documented from there before others (the CLI).
      if (!previous || (!previous.example && example) || (!previous.doc && doc)) {
        found.set(match[1], { id: match[1], name: match[2], file, doc, example: example?.trimEnd() ?? null });
      }
    });
  }
  return [...found.values()].sort((a, b) => a.name.localeCompare(b.name));
});

interface DeclaredPoint {
  id: string;
  plugin: string;
  slug: string;
  interface?: string;
  declarative: boolean;
}

/** Points the bundled plugins declare for other plugins. */
const pluginPoints = cache(async (): Promise<DeclaredPoint[]> => {
  const bundled = (parse(await read("crates/app/devforge-desktop/bundled-plugins.toml")) as { plugins: string[] }).plugins;
  const out: DeclaredPoint[] = [];
  for (const file of await files("plugins", (n) => n === "plugin.toml")) {
    if (!bundled.includes(file.split("/")[1] ?? "")) continue;
    const manifest = parse(await read(file)) as {
      plugin: { id: string };
      "extension-points"?: { name: string; interface?: string; declarative?: boolean }[];
    };
    for (const point of manifest["extension-points"] ?? []) {
      out.push({
        id: `${manifest.plugin.id}.${point.name}`,
        plugin: manifest.plugin.id,
        slug: file.split("/")[1] ?? "",
        ...(point.interface ? { interface: point.interface } : {}),
        declarative: point.declarative ?? false,
      });
    }
  }
  return out.sort((a, b) => a.id.localeCompare(b.id));
});

const pointText = {
  en: {
    intro:
      "Generated from the platform’s sources and the manifests of the bundled plugins. A plugin contributes to a point with an array of tables under `[[extensions.\"<point id>\"]]` in its `plugin.toml`; the payload belongs to the point’s owner, which checks it when the plugin loads and reports what does not fit.",
    platform: "Platform points",
    plugins: "Points of bundled plugins",
    pluginsIntro: "Plugins declare their own points under `[[extension-points]]`; their full id is the plugin id followed by the point name.",
    columns: "| Point | Plugin | Contributions |\n| --- | --- | --- |",
    code: (i?: string) => (i ? `code implementing \`${i}\`` : "data"),
    source: "source",
  },
  "zh-CN": {
    intro:
      "本页由平台源码与内置插件的清单自动生成。插件在 `plugin.toml` 中以 `[[extensions.\"<扩展点 id>\"]]` 表数组向扩展点贡献内容；内容由扩展点的所有者解释，插件加载时校验，不合规的会被报告。各扩展点的说明取自源码注释（英文）。",
    platform: "平台扩展点",
    plugins: "内置插件提供的扩展点",
    pluginsIntro: "插件在 `[[extension-points]]` 中声明自己的扩展点，完整 id 为插件 id 加扩展点名称。",
    columns: "| 扩展点 | 插件 | 贡献内容 |\n| --- | --- | --- |",
    code: (i?: string) => (i ? `实现 \`${i}\` 的代码` : "数据"),
    source: "源码",
  },
};

/** The extension point reference. */
export const extensionPointReference = cache(async (locale: Locale): Promise<string> => {
  const t = pointText[locale];
  const [platform, plugins] = await Promise.all([platformPoints(), pluginPoints()]);
  const parts = [t.intro, `## ${t.platform}`];
  for (const point of platform) {
    parts.push(
      `### ${point.name}`,
      `\`${point.id}\` · [${t.source}](${sourceFile}/${point.file})`,
      ...(point.doc ? [point.doc] : []),
      ...(point.example ? ["```toml\n" + point.example + "\n```"] : []),
    );
  }
  parts.push(`## ${t.plugins}`, t.pluginsIntro, t.columns + "\n" + plugins
    .map((p) => `| \`${p.id}\` | [${p.plugin}](../../plugins/${p.slug}/) | ${t.code(p.interface)} |`)
    .join("\n"));
  return parts.join("\n\n") + "\n";
});
