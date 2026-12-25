use std::fs;

use super::*;

/// A package that answers as Prettier does.
const STAND_IN: &str = r#"
const fs = require("node:fs");
module.exports = {
  clearConfigCache() { console.log("a plugin may print"); },
  async getFileInfo(path, { ignorePath }) {
    const ignored = fs.existsSync(ignorePath) && path.endsWith(fs.readFileSync(ignorePath, "utf8").trim());
    return { ignored, inferredParser: path.endsWith(".ts") ? "typescript" : null };
  },
  async resolveConfig() { return { semi: false }; },
  async format(text, options) {
    if (text.includes("(")) throw Object.assign(new SyntaxError("')' expected"), { loc: { start: { line: 1 } } });
    if (text.includes("!")) throw new Error("Cannot find plugin x");
    return `${text.trim()}${options.semi ? ";" : ""}\n`;
  },
};
"#;

#[test]
fn only_a_prettier_the_project_uses_formats_its_files() {
    let dir = tempfile::tempdir().expect("project");
    let root = dir.path();
    let file = root.join("web/a.ts");
    let package = root.join("node_modules/prettier");
    fs::create_dir_all(root.join("web")).expect("folder");
    fs::create_dir_all(&package).expect("folder");
    fs::write(root.join("web/.prettierrc.json"), "{}").expect("config");
    assert_eq!(installed(root, &file), None);
    fs::write(package.join("package.json"), r#"{ "main": "index.js" }"#).expect("package");
    fs::write(package.join("index.js"), STAND_IN).expect("code");
    assert_eq!(installed(root, &file).as_deref(), Some(root));
    assert_eq!(
        installed(root, &root.join("b.ts")),
        None,
        "says nothing of it"
    );
    fs::write(
        root.join("package.json"),
        r#"{ "devDependencies": { "prettier": "^3" } }"#,
    )
    .expect("package");
    assert!(installed(root, &root.join("b.ts")).is_some());
    assert_eq!(installed(root, &root.join("node_modules/x/a.ts")), None);
    assert_eq!(
        installed(&root.join("web"), &file),
        None,
        "not the project's"
    );

    let Some(node) = crate::run::on_path("node") else {
        eprintln!("skipped: no Node.js here");
        return;
    };
    let formatters = Formatters::default();
    let format = |name: &str, text: &str| formatters.format(&node, root, &root.join(name), text);
    assert_eq!(
        format("a.ts", "  let a = \"\u{2028}é\"\n\n").expect("formatted")["text"],
        "let a = \"\u{2028}é\"\n"
    );
    assert_eq!(
        format("a.ts", "f(").expect("answer")["reason"],
        "prettier.syntax"
    );
    assert_eq!(format("a.bin", "x").expect("answer")["pass"], true);
    fs::write(root.join(".prettierignore"), "c.ts\n").expect("ignore");
    assert_eq!(format("c.ts", "x").expect("answer")["pass"], true);
    let error = format("a.ts", "!").expect_err("broken");
    assert_eq!(error.code(), "javascript.prettier-failed");
    assert!(error.to_string().contains("plugin x") || error.params().contains_key("reason"));
    assert!(format("a.ts", "x").is_ok(), "started again");
}
