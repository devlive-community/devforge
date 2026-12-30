import { readdir, readFile } from "node:fs/promises";
import { join, relative } from "node:path";
import { cache } from "react";
import { parse } from "smol-toml";
import { fieldTable, fieldsOf, inLocale, type Field } from "./fields";
import { groups } from "./points";
import { pluginPoints as offeredPoints } from "./points/plugins";
import type { Method, PointText } from "./points/types";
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

/** Points behind `[[actions]]` and `[settings]`, which manifests write as tables of their own. */
const tables = new Set(["actions", "settings"]);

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
      if (tables.has(match[2])) return;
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
      "A plugin adds something to DevForge by contributing to an extension point: an array of tables under `[[extensions.\"<point id>\"]]` in its `plugin.toml`. For each point, this page says what it is for, what every field does, and which methods the plugin’s code answers.",
    reading:
      "Entries are checked when the plugin loads: a missing required field or an unknown one is reported in the plugin manager. A text users read is written as a key of `locales/en.json`, never as the text itself. The types and required fields are read from the sources, so they fit this version.",
    code: "Methods answered by the code that `impl` names. A `?` marks what may be left out.",
    given: "Given",
    answers: "Answers",
    overview: "| Point | What it is for |\n| --- | --- |",
    plugins: "Points of bundled plugins",
    pluginsIntro: "Plugins open points of their own under `[[extension-points]]`; the full id is the plugin id followed by the point’s name. Depend on the plugin whose point you use.",
    source: "source",
  },
  "zh-CN": {
    intro:
      "插件通过扩展点为 DevForge 增加内容：在 `plugin.toml` 中写 `[[extensions.\"<扩展点 id>\"]]` 表数组。本页说明每个扩展点的用途、每个字段的作用，以及插件代码需要回答的方法。",
    reading:
      "插件加载时会检查这些条目：缺少必填字段或写了未知字段时，会在插件管理器中显示。用户能看到的文字都写 `locales/en.json` 中的键，不直接写文字。类型和是否必填读取自源码，与当前版本一致。",
    code: "由 `impl` 指定的代码回答以下方法，带 `?` 的部分可以省略。",
    given: "参数",
    answers: "返回",
    overview: "| 扩展点 | 用途 |\n| --- | --- |",
    plugins: "内置插件提供的扩展点",
    pluginsIntro: "插件用 `[[extension-points]]` 开放自己的扩展点，完整 id 为插件 id 加扩展点名称。使用时要依赖提供它的插件。",
    source: "源码",
  },
};

/** The methods as a list: what they are given and answer is too wide for a table. */
function methodList(methods: readonly Method[], locale: Locale): string {
  const t = pointText[locale];
  return methods
    .map((method) => {
      const names = method.name.split(", ").map((name) => `**\`${name}\`**`).join(", ");
      return [
        `- ${names}: ${inLocale(method.does, locale)}`,
        ...(method.given ? [`  - ${t.given} \`${method.given}\``] : []),
        ...(method.answers ? [`  - ${t.answers} \`${method.answers}\``] : []),
      ].join("\n");
    })
    .join("\n");
}

/** What the page says of a point below its heading. */
async function describe(id: string, text: Omit<PointText, "sources"> & Partial<Pick<PointText, "sources">>, example: string | null, locale: Locale): Promise<string[]> {
  const read = (await Promise.all((text.sources ?? []).map(fieldsOf))).flat();
  const fields: Field[] = [...(text.more ?? []), ...read].sort((a, b) => Number(b.name === "id") - Number(a.name === "id"));
  const shown = text.example ?? example;
  if (!shown) throw new Error(`${id}: no example`);
  return [
    inLocale(text.does, locale),
    "```toml\n" + shown + "\n```",
    fieldTable(id, fields, text.fields, locale),
    ...(text.methods ? [pointText[locale].code, methodList(text.methods, locale)] : []),
    ...(text.notes ?? []).map((note) => inLocale(note, locale)),
  ];
}

/** The extension point reference. */
export const extensionPointReference = cache(async (locale: Locale): Promise<string> => {
  const t = pointText[locale];
  const [platform, plugins] = await Promise.all([platformPoints(), pluginPoints()]);
  const left = new Map(platform.map((point) => [point.name, point]));
  const parts = [t.intro, t.reading];
  const details: string[] = [];
  for (const { title, points } of groups) {
    const names = Object.keys(points).sort();
    const rows = names.map((name) => `| [${name}](#${name.toLowerCase()}) | ${inLocale(points[name]!.does, locale).replace(/\|/g, "\\|")} |`);
    parts.push(`**${inLocale(title, locale)}**`, `${t.overview}\n${rows.join("\n")}`);
    details.push(`## ${inLocale(title, locale)}`);
    for (const name of names) {
      const point = left.get(name);
      if (!point) throw new Error(`${name}: its text is of a point that is gone`);
      left.delete(name);
      details.push(`### ${name}`, `\`${point.id}\` · [${t.source}](${sourceFile}/${point.file})`, ...(await describe(point.id, points[name]!, point.example, locale)));
    }
  }
  const [missing] = left.keys();
  if (missing) throw new Error(`${missing}: say in docs/lib/points what it is for and what its fields do`);
  parts.push(...details);
  parts.push(`## ${t.plugins}`, t.pluginsIntro);
  for (const point of plugins) {
    const text = offeredPoints[point.id];
    if (!text) throw new Error(`${point.id}: say in docs/lib/points/plugins.ts what it is for and what its fields do`);
    parts.push(`### ${point.id.split(".").pop() ?? point.id}`, `\`${point.id}\` · [${point.plugin}](../../plugins/${point.slug}/)`, ...(await describe(point.id, text, null, locale)));
  }
  return parts.join("\n\n") + "\n";
});
