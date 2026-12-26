use std::path::Path;
use std::sync::Arc;

use devforge_json_schema::{Loader, Settings};
use serde_json::json;

use super::{Asked, complete, definition, hover};
use crate::structure::tests::Offline;

/// Asks `question` at the `|` of `text`, the file `path`, whose schema is `s.json` beside it.
fn asked<T>(path: &Path, text: &str, question: impl Fn(&Asked<'_>) -> T) -> T {
    let offset = text.find('|').expect("a mark");
    let text = text.replacen('|', "", 1);
    let loader = Arc::new(Loader::new(Arc::new(Offline), None));
    let settings = Settings {
        mappings: vec![(vec!["*.toml".into()], "s.json".into())],
        download: false,
    };
    question(&Asked {
        loader: &loader,
        settings: &settings,
        path,
        text: &text,
        offset,
    })
}

fn folder() -> tempfile::TempDir {
    let folder = tempfile::tempdir().expect("folder");
    let schema = json!({
        "properties": {
            "package": { "type": "object", "description": "What it is", "required": ["name"], "properties": {
                "edition": { "enum": ["2021", "2024"], "description": "The edition" },
                "name": { "type": "string" },
                "old": { "deprecated": true },
                "publish": { "type": "boolean" },
                "a b": { "type": "array" },
            } },
            "bin": { "type": "array", "items": { "type": "object", "properties": { "path": { "type": "string" } } } },
            "count": { "type": "integer", "default": 3 },
        },
    });
    std::fs::write(folder.path().join("s.json"), schema.to_string()).expect("schema");
    folder
}

fn inserts(folder: &Path, text: &str) -> Vec<String> {
    let items = asked(&folder.join("a.toml"), text, complete);
    let insert = |item: &serde_json::Value| {
        let insert = item.get("insert").or(item.get("label"));
        insert
            .and_then(|i| i.as_str())
            .unwrap_or_default()
            .to_string()
    };
    items.iter().map(insert).collect()
}

#[test]
fn names_and_values_come_from_the_schema() {
    let folder = folder();
    let inserts = |text: &str| inserts(folder.path(), text);
    assert_eq!(inserts("[|]"), ["package"]);
    assert_eq!(inserts("[[|]]"), ["bin"]);
    assert_eq!(
        inserts("[package]\npublish = true\n|"),
        [
            "name = \"${1}\"",
            "\"a b\" = [${1}]",
            "edition = ${1}",
            "old = ${1}"
        ]
    );
    assert_eq!(inserts("[package]\ned| = 1")[2], "edition");
    assert_eq!(inserts("[package]\nedition = |"), ["\"2021\"", "\"2024\""]);
    assert_eq!(
        inserts("[package]\nedition = \"20|\""),
        ["\"2021\"", "\"2024\""]
    );
    assert_eq!(inserts("package.publish = |"), ["true", "false"]);
    assert_eq!(inserts("count = |"), ["3"]);
    assert_eq!(inserts("[[bin]]\n[[bin]]\n|"), ["path = \"${1}\""]);
    assert_eq!(inserts("bin = [{ | }]"), ["path = \"${1}\""]);
    assert_eq!(inserts("# |"), Vec::<String>::new());
}

#[test]
fn a_name_is_explained() {
    let folder = folder();
    let told = |text: &str| {
        asked(&folder.path().join("a.toml"), text, |a| {
            hover(a).map(|(text, _)| text)
        })
    };
    assert_eq!(
        told("[pack|age]").as_deref(),
        Some("`package`: object\n\nWhat it is")
    );
    assert_eq!(
        told("[package]\nedi|tion = '2021'").as_deref(),
        Some("`edition`\n\nThe edition\n\n- `\"2021\"`\n- `\"2024\"`")
    );
    assert_eq!(told("[package]\nother| = 1"), None);
    assert_eq!(told("[[bi|n]]").as_deref(), Some("`bin`: array"));
}

#[test]
fn values_lead_to_files_and_the_workspace() {
    let folder = tempfile::tempdir().expect("folder");
    let root = folder.path();
    let write = |path: &str, text: &str| {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("folder")).expect("folder");
        std::fs::write(path, text).expect("file");
    };
    let workspace = "[workspace]\nmembers = [\"crates/*\"]\n[workspace.dependencies]\nserde = \"1\"\n[workspace.package]\nedition = \"2024\"\n";
    write("Cargo.toml", workspace);
    write("crates/a/Cargo.toml", "");
    write("crates/a/README.md", "");
    write("crates/b/Cargo.toml", "");
    write("crates/none/x.txt", "");
    let found = |path: &str, text: &str| -> Vec<String> {
        let found = asked(&root.join(path), text, definition);
        let one = |(path, span): &(std::path::PathBuf, devforge_json_schema::Span)| {
            let path = path.strip_prefix(root).expect("in the folder");
            format!(
                "{} {}",
                path.to_string_lossy().replace('\\', "/"),
                span.start
            )
        };
        found.iter().map(one).collect()
    };
    assert_eq!(
        found("Cargo.toml", "[workspace]\nmembers = [\"cra|tes/*\"]"),
        ["crates/a/Cargo.toml 0", "crates/b/Cargo.toml 0"]
    );
    let a = "crates/a/Cargo.toml";
    assert_eq!(
        found(a, "[dependencies]\nb = { path = \"../|b\" }"),
        ["crates/b/Cargo.toml 0"]
    );
    assert_eq!(
        found(a, "[package]\nreadme = \"READ|ME.md\""),
        ["crates/a/README.md 0"]
    );
    assert_eq!(found(a, "x = \"noth|ing\""), Vec::<String>::new());
    let serde = format!("Cargo.toml {}", workspace.find("serde").expect("there"));
    assert_eq!(
        found(a, "[dependencies]\nser|de.workspace = true"),
        std::slice::from_ref(&serde)
    );
    assert_eq!(
        found(a, "[dev-dependencies]\nserde = { work|space = true }"),
        std::slice::from_ref(&serde)
    );
    assert_eq!(found(a, "[dependencies]\nserde.workspace = tr|ue"), [serde]);
    let edition = format!("Cargo.toml {}", workspace.find("edition").expect("there"));
    assert_eq!(found(a, "[package]\nedi|tion.workspace = true"), [edition]);
    assert_eq!(found(a, "[package]\nna|me = \"a\""), Vec::<String>::new());
}
