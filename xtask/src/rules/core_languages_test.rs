use super::*;

fn found(path: &str, text: &str) -> usize {
    let file = SourceFile {
        path: path.into(),
        text: text.into(),
    };
    check(&[file]).len()
}

#[test]
fn a_list_of_languages_in_the_core_is_refused() {
    let core = "crates/app/devforge-desktop/src/a.rs";
    let list = "const A: &[&str] = &[\n    \"java\",\n    \"kt\",\n    \"py\",\n];\n";
    assert_eq!(found(core, list), 1);
    assert_eq!(found("plugins/x/backend/src/a.rs", list), 0);
    assert_eq!(found("crates/app/devforge-desktop/src/a_test.rs", list), 0);
    let page = "const N = {\n  java: \"Java\",\n  go: \"Go\",\n  lua: \"Lua\",\n};\n";
    assert_eq!(found("frontend/app/src/a.ts", page), 1);
    assert_eq!(
        found(core, "let a = \"java\";\n// \"kt\", \"py\", \"go\"\n"),
        0
    );
    let allowed = format!("// df-allow: {RULE} the marks of a file format\n{list}");
    assert_eq!(
        found(core, &allowed.replace("&[\n    \"java\"", "&[\"java\"")),
        0
    );
}
