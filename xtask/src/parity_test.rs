use std::collections::BTreeSet;
use std::fs;

use super::{Counterpart, Table, compare, rust_methods, wit_functions};
use crate::shell;

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn table(text: &str) -> Table {
    Table::parse(text).expect("table parses")
}

#[test]
fn table_reads_rust_pairs_and_gaps() {
    let table = table(
        r#"
surface = ["Plugin"]
[wit]
"plugin.activate" = "Plugin::activate"
"plugin.export-state" = { gap = "not hot-updated" }
[rust-only]
"Plugin::project_opened" = "lifecycle hook"
"#,
    );
    assert_eq!(table.surface, ["Plugin"]);
    assert_eq!(
        table.wit["plugin.activate"],
        Counterpart::Rust("Plugin::activate".into())
    );
    assert_eq!(
        table.wit["plugin.export-state"],
        Counterpart::Gap {
            gap: "not hot-updated".into()
        }
    );
    assert_eq!(table.rust_only.len(), 1);
}

#[test]
fn rust_methods_takes_public_trait_and_inherent_methods_of_the_surface() {
    let source = r"
pub trait Plugin {
    fn activate(&self);
    fn deactivate(&self) {}
}
trait Hidden { fn nope(&self); }
pub struct PluginContext;
impl PluginContext {
    pub fn id(&self) {}
    fn private(&self) {}
    pub(crate) fn internal(&self) {}
}
impl Clone for PluginContext { fn clone(&self) -> Self { Self } }
pub struct Other;
impl Other { pub fn ignored(&self) {} }
";
    let surface = vec!["Plugin".to_string(), "PluginContext".to_string()];
    assert_eq!(
        rust_methods(source, &surface).expect("parses"),
        set(&[
            "Plugin::activate",
            "Plugin::deactivate",
            "PluginContext::id"
        ])
    );
}

#[test]
fn a_complete_table_has_no_problems() {
    let table = table(
        r#"
surface = ["Plugin"]
[wit]
"plugin.activate" = "Plugin::activate"
"plugin.export-state" = { gap = "not hot-updated" }
[rust-only]
"Plugin::hook" = "lifecycle hook"
"#,
    );
    let report = compare(
        &table,
        &set(&["plugin.activate", "plugin.export-state"]),
        &set(&["Plugin::activate", "Plugin::hook"]),
    );
    assert!(report.problems.is_empty(), "{:?}", report.problems);
    assert_eq!((report.paired, report.gaps), (1, 1));
}

#[test]
fn drift_on_either_side_is_reported() {
    let table = table(
        r#"
surface = ["Plugin"]
[wit]
"plugin.activate" = "Plugin::start"
"plugin.removed" = { gap = "gone" }
"plugin.blank" = { gap = " " }
[rust-only]
"Plugin::removed" = "gone"
"#,
    );
    let report = compare(
        &table,
        &set(&["plugin.activate", "plugin.added", "plugin.blank"]),
        &set(&["Plugin::activate", "Plugin::extra"]),
    );
    let text = report.problems.join("\n");
    for expected in [
        "`plugin.added` has no entry",
        "paired with `Plugin::start`, which is not a method",
        "gap of WIT function `plugin.blank` needs a reason",
        "entry `plugin.removed` names no function",
        "`Plugin::activate` is paired with no WIT function",
        "`Plugin::extra` is paired with no WIT function",
        "rust-only entry `Plugin::removed` names no method",
    ] {
        assert!(text.contains(expected), "missing `{expected}` in:\n{text}");
    }
    assert_eq!(report.problems.len(), 7, "{text}");
}

#[test]
fn a_method_cannot_be_both_paired_and_rust_only() {
    let table = table(
        r#"
surface = ["Plugin"]
[wit]
"plugin.activate" = "Plugin::activate"
[rust-only]
"Plugin::activate" = "twice"
"#,
    );
    let report = compare(
        &table,
        &set(&["plugin.activate"]),
        &set(&["Plugin::activate"]),
    );
    assert_eq!(report.problems.len(), 1);
    assert!(report.problems[0].contains("also listed as rust-only"));
}

#[test]
fn wit_functions_names_interface_functions_and_resource_methods() {
    let dir = std::env::temp_dir().join(format!("xtask-parity-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("temp dir");
    fs::write(
        dir.join("api.wit"),
        "package test:api@1.0.0;\n\
         interface types { type json = string; }\n\
         interface jobs {\n  use types.{json};\n  resource job { wait: func() -> json; }\n  start: func() -> job;\n}\n\
         interface plugin { run: func(); }\n\
         world w { import jobs; export plugin; }\n",
    )
    .expect("write wit");
    let functions = wit_functions(&dir, "w");
    let _ = fs::remove_dir_all(&dir);
    assert_eq!(
        functions.expect("wit parses"),
        set(&["jobs.job.wait", "jobs.start", "plugin.run"])
    );
}

#[test]
fn the_repository_table_is_complete() {
    let root = shell::repo_root();
    let table = Table::parse(&fs::read_to_string(root.join(super::TABLE)).expect("table"))
        .expect("table parses");
    let wit = wit_functions(&root.join(super::WIT_DIR), super::WORLD).expect("wit parses");
    let rust = super::rust_surface(&root.join(super::RUST_API), &table.surface).expect("rust");
    let report = compare(&table, &wit, &rust);
    assert!(report.problems.is_empty(), "{:#?}", report.problems);
    assert!(report.paired > 0);
}
