use std::fs;

use super::*;

/// A package that answers as ESLint does: `var` is a finding with a fix, and a rule file next
/// to the configuration may fail.
const STAND_IN: &str = r#"
const fs = require("node:fs");
console.log("a configuration may print");
class ESLint {
  constructor({ cwd }) { this.cwd = cwd; }
  async isPathIgnored(path) { return path.includes("ignored"); }
  async lintFiles([path]) {
    if (fs.existsSync(`${this.cwd}/broken`)) throw new Error("Cannot find plugin x\nmore");
    const text = fs.readFileSync(path, "utf8");
    const messages = [...text.matchAll(/\bvar\b/g)].map((m) => {
      const before = text.slice(0, m.index).split("\n");
      const column = before.at(-1).length + 1;
      return { ruleId: "no-var", severity: 2, message: "Unexpected var.", line: before.length, column,
        endLine: before.length, endColumn: column + 3, fix: { range: [m.index, m.index + 3], text: "let" } };
    });
    return [{ filePath: path, messages: [...messages, { ruleId: null, severity: 1, message: "about no place" }] }];
  }
}
module.exports = { ESLint, loadESLint: async () => ESLint };
"#;

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("project");
    let package = dir.path().join("node_modules/eslint");
    fs::create_dir_all(&package).expect("folders");
    fs::write(package.join("package.json"), r#"{ "main": "index.js" }"#).expect("package");
    fs::write(package.join("index.js"), STAND_IN).expect("code");
    fs::create_dir_all(dir.path().join("web/src")).expect("folders");
    dir
}

#[test]
fn a_file_is_checked_by_the_nearest_configuration_of_its_project() {
    let dir = project();
    let root = dir.path();
    let file = root.join("web/src/a.ts");
    assert_eq!(setup(root, &file), None, "no configuration");
    fs::write(root.join("package.json"), r#"{ "eslintConfig": {} }"#).expect("package");
    assert!(!setup(root, &file).expect("rc").flat);
    fs::write(root.join("web/eslint.config.mjs"), "").expect("config");
    let found = setup(root, &file).expect("flat");
    assert!(found.flat);
    assert_eq!(found.folder, root.join("web"));
    assert_eq!(found.package, root.join("node_modules/eslint"));
    assert_eq!(setup(root, &root.join("node_modules/x/a.js")), None);
    // What lies above the project is not the project's.
    assert_eq!(setup(&root.join("web"), &file), None);
}

#[test]
fn files_are_checked_and_mended() {
    let Some(node) = crate::run::on_path("node") else {
        eprintln!("skipped: no Node.js here");
        return;
    };
    let dir = project();
    let root = dir.path();
    fs::write(root.join("eslint.config.js"), "").expect("config");
    let file = root.join("a.js");
    let text = "// 你😀\nlet s = '😀'; var a = 1;\nvar b;\n";
    fs::write(&file, text).expect("file");
    let setup = setup(root, &file).expect("setup");
    let linters = Linters::default();
    let answer = linters.check(&node, &setup, &file).expect("checked");
    assert_eq!(
        answer["findings"],
        json!([
            { "line": 2, "column": 14, "length": 3, "severity": "error", "message": "Unexpected var.", "source": "ESLint", "code": "no-var" },
            { "line": 3, "column": 1, "length": 3, "severity": "error", "message": "Unexpected var.", "source": "ESLint", "code": "no-var" },
        ])
    );

    let first = text.find("var").expect("var");
    assert_eq!(linters.fixes(&file, text, 0), Value::Null);
    assert_eq!(
        linters.fixes(&file, "other", 0),
        Value::Null,
        "another text"
    );
    let fixes = linters.fixes(&file, text, first + 1);
    assert_eq!(fixes["fixes"][0]["params"]["rule"], "no-var");
    assert_eq!(fixes["fixes"][1]["id"], ALL);
    let one = linters.fix(&file, text, "0");
    assert_eq!(
        one["changes"][0]["edits"],
        json!([{ "start": first, "end": first + 3, "old": "var", "text": "let" }])
    );
    let all = linters.fix(&file, text, ALL);
    assert_eq!(all["changes"][0]["edits"].as_array().map(Vec::len), Some(2));

    let ignored = root.join("ignored.js");
    fs::write(&ignored, "var x;").expect("file");
    let answer = linters.check(&node, &setup, &ignored).expect("ignored");
    assert_eq!(answer, json!({ "findings": [] }));

    fs::write(root.join("broken"), "").expect("broken");
    let error = linters.check(&node, &setup, &file).expect_err("broken");
    assert_eq!(error.code(), "javascript.eslint-failed");
    assert!(format!("{error:?}").contains("Cannot find plugin x"));
    fs::remove_file(root.join("broken")).expect("mended");
    assert!(linters.check(&node, &setup, &file).is_ok());
}
