import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

import { PLAIN } from "./ansi.ts";
import { compile, finder } from "./links.ts";
import { fileName, problemsOf } from "./problems.ts";

function declared(plugin: string): RegExp[] {
  const manifest = readFileSync(new URL(`../../../../plugins/${plugin}/plugin.toml`, import.meta.url), "utf8");
  return compile([...manifest.matchAll(/^pattern = '(.*)'$/gm)].map((m) => m[1] ?? ""));
}

const told = (plugin: string, text: string) =>
  problemsOf([{ pieces: [{ text, style: PLAIN }] }], finder(declared(plugin))).map((p) => [p.severity, fileName(p.place), p.line, p.column, p.message]);

test("Maven's compiler errors are listed once, before its warnings", () => {
  const text = [
    "[WARNING] /p/src/Old.java:[3,8] [deprecation] stop() in Thread has been deprecated",
    "[ERROR] COMPILATION ERROR : ",
    "[ERROR] /p/src/Main.java:[12,5] cannot find symbol",
    "  symbol:   variable missing",
    "[ERROR] Failed to execute goal compile: Compilation failure",
    "[ERROR] /p/src/Main.java:[12,5] cannot find symbol",
    "",
  ].join("\n");
  assert.deepEqual(told("maven", text), [
    ["error", "Main.java", 12, 5, "cannot find symbol"],
    ["warning", "Old.java", 3, 8, "[deprecation] stop() in Thread has been deprecated"],
  ]);
});

test("the errors of Gradle's Java and Kotlin compilers are listed", () => {
  const text = [
    "/p/src/Main.java:9: 错误: 找不到符号",
    "C:\\p\\src\\Main.java:4: warning: [removal] old",
    "e: file:///p/src/Main.kt:3:5 Unresolved reference: x",
    "w: /p/src/Main.kt:7:1: Variable is never used",
    "",
  ].join("\n");
  assert.deepEqual(told("gradle", text), [
    ["error", "Main.java", 9, 1, "找不到符号"],
    ["error", "Main.kt", 3, 5, "Unresolved reference: x"],
    ["warning", "Main.java", 4, 1, "[removal] old"],
    ["warning", "Main.kt", 7, 1, "Variable is never used"],
  ]);
});

test("a stack trace is no problem of a compiler", () => {
  assert.deepEqual(told("jvm", "\tat com.example.Main.run(Main.java:12)\n"), []);
});
