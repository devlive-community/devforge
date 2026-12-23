use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::{SqlPlugin, Texts};

struct Project {
    _dir: tempfile::TempDir,
    root: PathBuf,
    unsaved: Texts,
}

impl Project {
    fn new(files: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().expect("temp");
        let root = dir.path().to_path_buf();
        for (path, text) in files {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().expect("folder")).expect("folder");
            std::fs::write(path, text).expect("write");
        }
        Self {
            _dir: dir,
            root,
            unsaved: Texts::new(),
        }
    }

    fn ask(&self, method: &str, more: Value) -> Value {
        let path = self.root.join("q.sql");
        let text = std::fs::read_to_string(&path).expect("script");
        let mut args = json!({ "path": path, "text": text });
        for (key, value) in more.as_object().expect("args") {
            args[key] = value.clone();
        }
        SqlPlugin::default()
            .answer(
                method,
                args,
                None,
                |folder| folder == self.root,
                &self.unsaved,
            )
            .expect("an answer")
    }

    /// The files a change set leaves, each checked to say what the edits take away.
    fn after(&self, set: &Value) -> Vec<(String, String)> {
        let changes = set["changes"].as_array().expect("changes");
        changes
            .iter()
            .map(|change| {
                let path = Path::new(change["path"].as_str().expect("path"));
                let mut text = std::fs::read_to_string(path).expect("file");
                for edit in change["edits"].as_array().expect("edits").iter().rev() {
                    let at = |key: &str| edit[key].as_u64().expect("offset") as usize;
                    assert_eq!(
                        text[at("start")..at("end")],
                        *edit["old"].as_str().expect("old")
                    );
                    text.replace_range(
                        at("start")..at("end"),
                        edit["text"].as_str().expect("text"),
                    );
                }
                let name = path.strip_prefix(&self.root).expect("inside");
                let name = name.to_string_lossy().replace('\\', "/");
                (name, text)
            })
            .collect()
    }
}

fn keys(set: &Value) -> Vec<&str> {
    let conflicts = set["conflicts"].as_array().expect("conflicts");
    conflicts.iter().filter_map(|c| c["key"].as_str()).collect()
}

fn project() -> Project {
    Project::new(&[
        ("q.sql", "SELECT u.name FROM `users` u; -- users\n"),
        (
            "db/migration/V1__users.sql",
            "CREATE TABLE users (id int, name text);\n",
        ),
        (
            "src/A.java",
            "String s = \"select * from users\"; int users2;\n",
        ),
        ("target/B.java", "users"),
    ])
}

#[test]
fn references_are_found_in_every_script() {
    let project = project();
    let found = project.ask("references", json!({ "offset": 9 }));
    assert_eq!(
        found,
        json!([
            { "path": project.root.join("q.sql"), "start": 9, "end": 13 },
            { "path": project.root.join("db").join("migration").join("V1__users.sql"), "start": 28, "end": 32 },
        ])
    );
}

#[test]
fn a_table_is_renamed_in_scripts_and_where_asked_in_text() {
    let project = project();
    assert_eq!(
        project.ask("prepareRename", json!({ "offset": 22 })),
        json!({ "start": 20, "end": 25, "name": "users", "textOccurrences": true })
    );
    let set = project.ask("rename", json!({ "offset": 22, "newName": "people" }));
    let files = |set: &Value| {
        project
            .after(set)
            .into_iter()
            .map(|(path, text)| format!("{path}: {}", text.trim_end()))
            .collect::<Vec<_>>()
    };
    let migration = "db/migration/V1__users.sql: CREATE TABLE people (id int, name text);";
    assert_eq!(
        files(&set),
        ["q.sql: SELECT u.name FROM `people` u; -- users", migration]
    );
    assert_eq!(keys(&set), ["rename.migration"]);
    let set = project.ask(
        "rename",
        json!({ "offset": 22, "newName": "people", "textOccurrences": true }),
    );
    assert_eq!(
        files(&set),
        [
            "q.sql: SELECT u.name FROM `people` u; -- people",
            migration,
            "src/A.java: String s = \"select * from people\"; int users2;",
        ]
    );
}

#[test]
fn a_name_that_is_taken_or_not_one_is_refused() {
    let project = project();
    let set = project.ask("rename", json!({ "offset": 9, "newName": "id" }));
    assert_eq!(keys(&set), ["rename.column-exists", "rename.migration"]);
    assert_eq!(
        project.ask("rename", json!({ "offset": 9, "newName": "or der" })),
        json!({ "problem": "rename.invalid-name" })
    );
    let project = Project::new(&[("q.sql", "SELECT 1 FROM nowhere")]);
    assert_eq!(
        project.ask("prepareRename", json!({ "offset": 16 })),
        json!({ "problem": "rename.not-in-scripts" })
    );
    assert_eq!(
        project.ask("prepareRename", json!({ "offset": 2 })),
        Value::Null
    );
}

#[test]
fn a_column_is_looked_for_as_text_only_beside_its_table() {
    let project = Project::new(&[
        ("q.sql", "CREATE TABLE users (name text);"),
        ("A.java", "\"select name from users\""),
        ("B.java", "String name;"),
    ]);
    let set = project.ask(
        "rename",
        json!({ "offset": 20, "newName": "title", "textOccurrences": true }),
    );
    let files: Vec<String> = project
        .after(&set)
        .into_iter()
        .map(|(path, _)| path)
        .collect();
    assert_eq!(files, ["q.sql", "A.java"]);
}

#[test]
fn files_changed_in_the_editor_are_read_from_it() {
    let mut project = Project::new(&[
        ("q.sql", "SELECT id FROM users;"),
        ("s.sql", "CREATE TABLE users (id int);"),
    ]);
    let schema = project.root.join("s.sql");
    project.unsaved.insert(
        schema.clone(),
        "-- new\nCREATE TABLE users (id int);".into(),
    );
    let found = project.ask("references", json!({ "offset": 16 }));
    assert_eq!(found[1], json!({ "path": schema, "start": 20, "end": 25 }));
}
