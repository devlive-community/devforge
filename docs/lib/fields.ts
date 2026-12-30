import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { cache } from "react";
import type { Locale } from "./site";

/** A text in English and in Chinese. */
export type Text = readonly [en: string, zh: string];
export const inLocale = (text: Text, locale: Locale) => (locale === "en" ? text[0] : text[1]);

/** The Rust structure a table of fields is about: its file below the repository, and its name. */
export interface Source {
  file: string;
  struct: string;
  /** What stands before the names of its fields, such as `models[].`. */
  under?: string;
  /** Fields of it that a plugin does not write. */
  hidden?: readonly string[];
}

export interface Field {
  name: string;
  type: Text;
  required: boolean;
}

const root = join(process.cwd(), "..");
const source = cache((file: string) => readFile(join(root, file), "utf8"));

const words: Record<string, Text> = {
  String: ["text", "文本"],
  bool: ["true / false", "true / false"],
  u8: ["whole number", "整数"],
  u16: ["whole number", "整数"],
  u32: ["whole number", "整数"],
  u64: ["whole number", "整数"],
  i32: ["whole number", "整数"],
  Value: ["table", "表"],
  Version: ["version", "版本号"],
  VersionReq: ["version range", "版本范围"],
  PluginId: ["plugin id", "插件 id"],
};

/** What to write for the Rust type `rust`. */
function typeOf(rust: string): Text {
  const inner = (name: string) => new RegExp(`^${name}<(.+)>$`).exec(rust)?.[1];
  const optional = inner("Option");
  if (optional) return typeOf(optional);
  const list = inner("Vec");
  if (list) {
    const one = typeOf(list);
    return [`list of ${one[0] === "text" ? "texts" : one[0] === "table" ? "tables" : `${one[0]}s`}`, `${one[1]}列表`];
  }
  const map = inner("BTreeMap");
  if (map) return ["table", "表"];
  if (rust.startsWith("(")) return ["pair of texts", "一对文本"];
  const last = rust.split("::").pop() ?? rust;
  return words[last] ?? ["table", "表"];
}

const camel = (name: string) => name.replace(/_(\w)/g, (_, letter: string) => letter.toUpperCase());

/** The enums a manifest writes as one of a few words. */
const choices = new Set([
  "Anchor", "Alignment", "Base", "Risk", "SymbolKind", "Capability", "Effort", "BuildAction", "PluginKind", "Edition", "Runtime",
  "DynamicMode", "Level", "ResourceKind",
]);

/** The fields of a structure as a manifest writes them, read from the Rust source. */
export async function fieldsOf({ file, struct, under = "", hidden = [] }: Source): Promise<Field[]> {
  const text = await source(file);
  const head = new RegExp(`((?:[ \\t]*#\\[[^\\n]*\\]\\n)*)[ \\t]*(?:pub(?:\\([a-z]+\\))? )?struct ${struct}\\b[^{;]*\\{\\n([\\s\\S]*?)\\n[ \\t]*\\}`).exec(text);
  if (!head) throw new Error(`${file}: no structure ${struct}`);
  const camelCase = /rename_all = "camelCase"/.test(head[1] ?? "");
  const fields: Field[] = [];
  let attributes = "";
  const body = (head[2] ?? "").replace(/\/\/\/?[^\n]*/g, "").replace(/#\[([\s\S]*?)\]\s*\n/g, (all) => `${all.replace(/\s+/g, " ").trim()}\n`);
  for (const line of body.split("\n").map((one) => one.trim())) {
    if (line.startsWith("#[")) {
      attributes += line;
      continue;
    }
    const field = /^(?:pub(?:\([a-z]+\))? )?(\w+): (.+),$/.exec(line);
    if (!field?.[1] || !field[2]) continue;
    const renamed = /rename = "([^"]+)"/.exec(attributes)?.[1];
    const name = renamed ?? (camelCase ? camel(field[1]) : field[1]);
    const required = !/\bdefault\b/.test(attributes) && !field[2].startsWith("Option<");
    attributes = "";
    if (hidden.includes(name)) continue;
    const bare = field[2].replace(/^(?:Option|Vec)<(.+)>$/, "$1").split("::").pop() ?? "";
    const list = field[2].startsWith("Vec<");
    const type: Text = choices.has(bare) ? (list ? ["list of words", "单词列表"] : ["word", "单词"]) : typeOf(field[2]);
    fields.push({ name: `${under}${name}`, type, required });
  }
  return fields;
}

const headings: Record<Locale, string> = {
  en: "| Field | Type | Required | What it does |\n| --- | --- | --- | --- |",
  "zh-CN": "| 字段 | 类型 | 必填 | 作用 |\n| --- | --- | --- | --- |",
};
const yes: Text = ["yes", "是"];
const no: Text = ["no", "否"];
const cell = (text: string) => text.replace(/\n/g, " ").replace(/\|/g, "\\|");

/**
 * The table of `fields` with what each does. Fails when one has no text or a text has no field,
 * so that the documentation cannot fall behind the sources.
 */
export function fieldTable(about: string, fields: Field[], texts: Readonly<Record<string, Text>>, locale: Locale): string {
  const names = new Set(fields.map((field) => field.name));
  const missing = [...names].filter((name) => !texts[name]);
  const gone = Object.keys(texts).filter((name) => !names.has(name));
  if (missing.length || gone.length) {
    throw new Error(`${about}: fields without a text: ${missing.join(", ") || "none"}; texts without a field: ${gone.join(", ") || "none"}`);
  }
  const rows = fields.map(
    (field) => `| \`${field.name}\` | ${inLocale(field.type, locale)} | ${inLocale(field.required ? yes : no, locale)} | ${cell(inLocale(texts[field.name] ?? ["", ""], locale))} |`,
  );
  return `${headings[locale]}\n${rows.join("\n")}`;
}
