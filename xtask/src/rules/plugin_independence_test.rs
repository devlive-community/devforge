use std::path::{Path, PathBuf};

use super::{RULE, check, is_core_code, plugin_ids, plugin_packages};
use crate::rules::SourceFile;

fn file(path: &str, text: &str) -> SourceFile {
    SourceFile {
        path: PathBuf::from(path),
        text: text.into(),
    }
}

fn plugins() -> Vec<SourceFile> {
    vec![
        file(
            "plugins/terminal/plugin.toml",
            "schema = 1\n[plugin]\nid = \"org.example.terminal\"\n",
        ),
        file(
            "plugins/terminal/package.json",
            r#"{ "name": "@example/plugin-terminal" }"#,
        ),
    ]
}

fn lines_flagged(core: SourceFile) -> Vec<usize> {
    let mut files = plugins();
    files.push(core);
    let violations = check(&files);
    assert!(violations.iter().all(|v| v.rule == RULE));
    violations.into_iter().map(|v| v.line).collect()
}

#[test]
fn reads_the_plugins_ids_and_packages() {
    assert_eq!(plugin_ids(&plugins()), ["org.example.terminal"]);
    assert_eq!(plugin_packages(&plugins()), ["@example/plugin-terminal"]);
}

#[test]
fn only_the_core_s_shipped_code_is_checked() {
    assert!(is_core_code(Path::new("crates/app/x/src/core.rs")));
    assert!(is_core_code(Path::new("frontend/app/src/App.tsx")));
    assert!(!is_core_code(Path::new("crates/app/x/src/core_test.rs")));
    assert!(!is_core_code(Path::new("frontend/app/src/menu.test.ts")));
    assert!(!is_core_code(Path::new("crates/x/fixtures/a/src/main.rs")));
    assert!(!is_core_code(Path::new("plugins/terminal/ui/terminal.js")));
    assert!(!is_core_code(Path::new("xtask/src/bundle.rs")));
}

#[test]
fn the_core_may_not_name_a_plugin() {
    let flagged = lines_flagged(file(
        "crates/app/x/src/core.rs",
        concat!(
            "let id = \"org.example.terminal\";\n",
            "let other = \"org.example.terminal-extras\";\n",
            "let point = \"org.example.platform.toolWindow\";\n",
            "let id = \"org.example.terminal\"; // df-allow: plugin-independence migration\n",
        ),
    ));
    assert_eq!(flagged, [1]);
}

#[test]
fn the_core_may_not_reach_into_plugins() {
    let flagged = lines_flagged(file(
        "frontend/app/src/welcome/Panel.tsx",
        concat!(
            "import { x } from \"../../../../plugins/terminal/ui/terminal.js\";\n",
            // The app's own folder of that name is not the plugins.
            "import { y } from \"../plugins/PluginsDialog.tsx\";\n",
            "import { z } from './plugins/list.ts';\n",
        ),
    ));
    assert_eq!(flagged, [1]);
    let flagged = lines_flagged(file(
        "crates/app/x/src/lib.rs",
        concat!(
            "const UI: &str = include_str!(\"../../../../plugins/terminal/ui/terminal.js\");\n",
            "let dir = Path::new(env!(\"CARGO_MANIFEST_DIR\")).join(\"../../../plugins/terminal\");\n",
            "let out = Path::new(env!(\"CARGO_MANIFEST_DIR\")).join(\"../../../target/bundled-plugins\");\n",
        ),
    ));
    assert_eq!(flagged, [1, 2]);
}

#[test]
fn the_core_may_not_depend_on_a_plugin_package() {
    let flagged = lines_flagged(file(
        "frontend/app/package.json",
        "{\n  \"dependencies\": {\n    \"@example/plugin-terminal\": \"workspace:*\",\n    \"react\": \"19.0.0\"\n  }\n}\n",
    ));
    assert_eq!(flagged, [3]);
}
