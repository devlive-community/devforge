// The encodings and line separators a file can be stored with.
import type { TextFormat } from "@devforge/editor";

export interface EncodingChoice {
  /** Its WHATWG name, which the core reports and takes. */
  name: string;
  /** What it is for, in names that need no translation. */
  script: string;
}

export const ENCODINGS: readonly EncodingChoice[] = [
  { name: "UTF-8", script: "Unicode" },
  { name: "GBK", script: "简体中文" },
  { name: "gb18030", script: "简体中文" },
  { name: "Big5", script: "繁體中文" },
  { name: "Shift_JIS", script: "日本語" },
  { name: "EUC-JP", script: "日本語" },
  { name: "ISO-2022-JP", script: "日本語" },
  { name: "EUC-KR", script: "한국어" },
  { name: "windows-1252", script: "Latin 1" },
  { name: "ISO-8859-15", script: "Latin 9" },
  { name: "ISO-8859-2", script: "Latin 2" },
  { name: "windows-1250", script: "Latin 2" },
  { name: "windows-1251", script: "Кириллица" },
  { name: "KOI8-R", script: "Русский" },
  { name: "windows-1253", script: "Ελληνικά" },
  { name: "windows-1254", script: "Türkçe" },
  { name: "windows-1255", script: "עברית" },
  { name: "windows-1256", script: "العربية" },
  { name: "windows-1258", script: "Tiếng Việt" },
  { name: "windows-874", script: "ไทย" },
  { name: "UTF-16LE", script: "Unicode" },
  { name: "UTF-16BE", script: "Unicode" },
];

export const SEPARATORS: readonly { value: TextFormat["lineSeparator"]; name: string; systems: string }[] = [
  { value: "lf", name: "LF", systems: "Unix, macOS" },
  { value: "crLf", name: "CRLF", systems: "Windows" },
  { value: "cr", name: "CR", systems: "Mac OS 9" },
];

const plain = (text: string) => text.toLowerCase().replace(/[-_\s]/g, "");

/** The encodings whose name or script has `query`, whatever its case, dashes and spaces. */
export function matching(query: string): readonly EncodingChoice[] {
  const wanted = plain(query);
  return ENCODINGS.filter(({ name, script }) => plain(name).includes(wanted) || plain(script).includes(wanted));
}
