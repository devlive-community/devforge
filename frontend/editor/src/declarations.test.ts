import assert from "node:assert/strict";
import { test } from "node:test";

import { declarationOf } from "./declarations.ts";

const FILES = `// Source code is decompiled from a .class file
package java.nio.file;

/** Use {@link #createDirectories} or createDirectories(dir) to make them. */
public final class Files {
    private static final String NAME = "createDirectories(";
    public static Path createDirectory(Path dir) { return dir; }
    public static Path createDirectories(Path dir, FileAttribute<?>... attrs) throws IOException {
        return Files.createDirectory(dir);
    }
    static List<String> lines;
}
`;

const at = (name: string) => {
  const found = declarationOf(FILES, name);
  return found && FILES.slice(found[0] - 12, found[1]);
};

test("a declaration is found past comments, strings and calls", () => {
  assert.equal(at("createDirectories"), "static Path createDirectories");
  assert.equal(at("createDirectory"), "static Path createDirectory");
  assert.equal(at("Files"), "final class Files");
  assert.equal(at("lines"), "ist<String> lines");
});

test("a name that is only used, or is no name, has none", () => {
  assert.equal(declarationOf("return go(1);\nx.go();", "go"), null);
  assert.equal(declarationOf("int a;", "a("), null);
  assert.equal(declarationOf("", "x"), null);
});
