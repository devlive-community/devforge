import assert from "node:assert/strict";
import { test } from "node:test";

import { kindsOf, shownKind } from "../ui/current.js";
import { byKind, shownKinds, defaultVersion, displayName, downloadable, megabytes, mergeOptions, productName, projectOptions } from "../ui/toolchains.js";

test("options of several providers merge without repeats", () => {
  const merged = mergeOptions([
    { options: { vendors: [{ id: "zulu", name: "Azul Zulu" }], versions: [{ major: 21, support: "lts" }] } },
    {
      options: {
        vendors: [
          { id: "temurin", name: "Eclipse Temurin" },
          { id: "zulu", name: "Zulu again" },
        ],
        versions: [{ major: 25, support: "lts" }, { major: 21 }],
      },
    },
    { options: {} },
  ]);
  assert.deepEqual(
    merged.vendors.map((v) => v.name),
    ["Azul Zulu", "Eclipse Temurin"],
  );
  assert.deepEqual(
    merged.versions.map((v) => v.major),
    [25, 21],
  );
});

test("downloads start at the newest long-term release", () => {
  assert.equal(
    defaultVersion([
      { major: 27, earlyAccess: true },
      { major: 26, support: "sts" },
      { major: 25, support: "lts" },
      { major: 21, support: "lts" },
    ]),
    25,
  );
  assert.equal(defaultVersion([{ major: 26, support: "sts" }]), 26);
  assert.equal(defaultVersion([{ major: 27, earlyAccess: true }]), 27);
  assert.equal(defaultVersion([]), null);
});

test("toolchains group by kind and sizes read in megabytes", () => {
  const entry = (/** @type {string} */ kind, /** @type {string} */ id) =>
    /** @type {any} */ ({ id, kind, vendor: null, version: "1", arch: "x64", home: "/", source: { type: "manual" }, features: [], missing: false, default: false });
  const groups = byKind([entry("maven", "m"), entry("jdk", "a"), entry("jdk", "b")]);
  assert.deepEqual(
    groups.map(([kind, list]) => [kind, list.map((e) => e.id)]),
    [
      ["jdk", ["a", "b"]],
      ["maven", ["m"]],
    ],
  );
  assert.equal(megabytes(205_789_624), 196);
  assert.equal(megabytes(10), 1);
  assert.equal(megabytes(undefined), null);
});

test("names show the vendor capitalized", () => {
  assert.equal(displayName({ vendor: "temurin", version: "21.0.5+11" }), "Temurin 21.0.5+11");
  assert.equal(displayName({ vendor: "llvm", version: "17.0.6" }), "LLVM 17.0.6");
  assert.equal(displayName({ vendor: null, version: "3.9.9" }), "3.9.9");
});

test("a kind is called by the product name its providers give", () => {
  const providers = [
    { kind: "jdk", product: null },
    { kind: "maven", product: "Maven" },
  ];
  assert.equal(productName("maven", providers), "Maven");
  assert.equal(productName("jdk", providers), null);
  assert.equal(productName("gradle", providers), null);
});

test("only kinds a running plugin provides are shown", () => {
  const providers = [
    { plugin: "org.devlive.devforge.maven", id: "maven", kind: "maven" },
    { plugin: "org.devlive.devforge.jvm", id: "temurin", kind: "jdk" },
    { plugin: "org.devlive.devforge.jvm", id: "zulu", kind: "jdk" },
  ];
  // Gradle toolchains are still recorded, but its plugin is disabled: no provider, no tab.
  assert.deepEqual(shownKinds(providers), ["jdk", "maven"]);
  assert.deepEqual(shownKinds([]), []);
  // What the project is made of comes first.
  assert.deepEqual(shownKinds(providers, ["go", "maven"]), ["maven", "jdk"]);
});

test("a project chooses among the toolchains that are there, first what it asks for", () => {
  const entry = (/** @type {string} */ id, /** @type {string} */ version, missing = false) =>
    /** @type {any} */ ({ id, version, vendor: "zulu", arch: "x64", missing });
  const entries = [entry("a", "21"), entry("b", "11"), entry("c", "8", true)];
  const automatic = (/** @type {string | null} */ name) => `auto ${name}`;
  assert.deepEqual(
    projectOptions(entries, { chosen: null, used: "b" }, automatic).map((o) => o.label),
    ["auto Zulu 11", "Zulu 21 · x64", "Zulu 11 · x64"],
  );
  assert.equal(projectOptions(entries, { chosen: "a", used: "a" }, automatic)[0]?.label, "auto null");
});

test("toolchains called the same are told apart by their folders", () => {
  const entry = (/** @type {string} */ id, /** @type {string} */ version) =>
    /** @type {any} */ ({ id, version, vendor: null, arch: "aarch64", home: `/sdk/${id}`, missing: false });
  const labels = projectOptions([entry("a", "3.12.1"), entry("b", "3.12.1"), entry("c", "3.11.0")], undefined, () => "auto").map((o) => o.label);
  assert.deepEqual(labels, ["auto", "3.12.1 · aarch64 · /sdk/a", "3.12.1 · aarch64 · /sdk/b", "3.11.0 · aarch64"]);
});

test("a kind can be downloaded unless its providers say they have none", () => {
  const providers = [{ kind: "go", downloads: false }, { kind: "jdk" }];
  assert.equal(downloadable("go", providers), false);
  assert.equal(downloadable("jdk", providers), true);
});

test("the status bar shows the kind of the file, else of the project", () => {
  const kind = (/** @type {string} */ name, /** @type {string[]} */ files, own = true) => ({ kind: name, product: name, files, own });
  const kinds = [kind("jdk", ["*.java", "pom.xml"]), kind("maven", ["pom.xml"]), kind("python", ["*.py"], false)];
  const shown = (/** @type {string | null} */ path, /** @type {string | null} */ before = null) => shownKind(kinds, path, before)?.kind;
  assert.equal(shown("/p/src/A.java"), "jdk");
  assert.equal(shown("C:\\p\\tool.py"), "python");
  assert.equal(shown("/p/README.md"), "jdk");
  assert.equal(shown("/p/README.md", "maven"), "maven");
  // One the project has nothing to do with is not kept.
  assert.equal(shown("/p/README.md", "python"), "jdk");
  assert.deepEqual(kindsOf(kinds, "/p/pom.xml").map((each) => each.kind), ["jdk", "maven"]);
  assert.equal(shownKind([kind("go", ["*.go"], false)], null, null), null);
});
