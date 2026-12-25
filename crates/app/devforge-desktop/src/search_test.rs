use std::fs;
use std::sync::Arc;

use devforge_base::PluginId;

use super::{Category, Search, index};
use crate::documents::Documents;
use crate::i18n::{PLATFORM, Translations};
use crate::menus::Menus;
use crate::settings::SettingsService;
use crate::testing::{FakeShell, projects};

struct Fixture {
    _project: tempfile::TempDir,
    search: Search,
}

fn fixture() -> Fixture {
    let project = tempfile::tempdir().expect("project");
    for path in [
        "src/main/java/demo/UserController.java",
        "src/main/java/demo/UserService.java",
        "src/main/resources/application.yml",
        "pom.xml",
        ".git/config",
    ] {
        let file = project.path().join(path);
        fs::create_dir_all(file.parent().expect("parent")).expect("dir");
        fs::write(file, "x").expect("write");
    }
    let shell = Arc::new(FakeShell::default());
    shell
        .projects
        .lock()
        .expect("projects")
        .insert("project-1".into(), project.path().to_path_buf());
    let translations = Arc::new(Translations::new(vec!["en-US".into()]).expect("translations"));
    let settings = Arc::new(
        SettingsService::new(&PluginId::parse(PLATFORM).expect("id"), None).expect("settings"),
    );
    let menus = Arc::new(
        Menus::new(
            Arc::clone(&translations),
            Arc::new(projects(&shell)),
            Arc::new(Documents::new().expect("documents")),
            Arc::default(),
        )
        .expect("menus"),
    );
    Fixture {
        _project: project,
        search: Search::new(shell, menus, settings, translations),
    }
}

fn titles(hits: &[super::Hit]) -> Vec<String> {
    hits.iter().map(|h| h.title.clone()).collect()
}

#[test]
fn indexes_project_files_without_vcs_metadata() {
    let f = fixture();
    let root = f.search.shell.project_of("project-1").expect("root");
    let names: Vec<String> = index(&root)
        .into_iter()
        .map(|(relative, _)| relative)
        .collect();
    assert_eq!(
        names,
        [
            "pom.xml",
            "src/main/java/demo/UserController.java",
            "src/main/java/demo/UserService.java",
            "src/main/resources/application.yml",
        ]
    );
}

#[test]
fn finds_files_by_name_with_their_folder() {
    let f = fixture();
    let hits = f.search.query("project-1", "uc", Some(Category::File), 10);
    assert_eq!(titles(&hits)[0], "UserController.java");
    assert_eq!(hits[0].detail, "src/main/java/demo");
    assert!(
        hits[0].data["path"]
            .as_str()
            .expect("path")
            .ends_with("UserController.java")
    );
    assert_eq!(hits[0].positions, [0, 4]);
    // Folders match too, ranked below names.
    let by_folder = f
        .search
        .query("project-1", "resources", Some(Category::File), 10);
    assert_eq!(titles(&by_folder), ["application.yml"]);
    // Nothing without a project or a query.
    assert!(
        f.search
            .query("welcome", "uc", Some(Category::File), 10)
            .is_empty()
    );
    assert!(
        f.search
            .query("project-1", "  ", Some(Category::File), 10)
            .is_empty()
    );
}

#[test]
fn finds_folders_by_name_and_path() {
    let f = fixture();
    let found = |query: &str, limit: usize| f.search.folders("project-1", query, limit);
    assert_eq!(found("", 3), ["src", "src/main", "src/main/java"]);
    assert_eq!(found("demo", 10), ["src/main/java/demo"]);
    assert_eq!(found("main/res/", 10), ["src/main/resources"]);
    assert!(f.search.folders("welcome", "", 10).is_empty());
}

#[test]
fn finds_actions_and_settings() {
    let f = fixture();
    let actions = f
        .search
        .query("project-1", "save all", Some(Category::Action), 10);
    assert_eq!(titles(&actions)[0], "Save All");
    assert_eq!(actions[0].detail, "File");
    // The effective keys, as this system reads them.
    let save = if cfg!(target_os = "macos") {
        "Cmd+S"
    } else {
        "Ctrl+S"
    };
    assert_eq!(actions[0].keybinding.as_deref(), Some(save));
    assert_eq!(actions[0].data["id"], "platform.saveAll");

    let settings = f
        .search
        .query("project-1", "font", Some(Category::Setting), 10);
    assert_eq!(titles(&settings)[0], "Font size");
    assert_eq!(settings[0].detail, "Editor");
    assert_eq!(settings[0].data["page"], "editor");
    // Keys match when titles do not.
    let by_key = f
        .search
        .query("project-1", "tabSize", Some(Category::Setting), 10);
    assert_eq!(by_key[0].data["key"], "editor.tabSize");
}

#[test]
fn all_takes_the_best_of_each_category() {
    let f = fixture();
    let hits = f.search.query("project-1", "s", None, 50);
    let has = |category| hits.iter().any(|h| h.category == category);
    assert!(has(Category::File) && has(Category::Action) && has(Category::Setting));
    assert!(hits.iter().filter(|h| h.category == Category::File).count() <= super::PER_CATEGORY);
}

#[test]
fn names_in_a_conversation_mean_files_of_the_project() {
    let f = fixture();
    let root = f._project.path();
    let whole = root.join("pom.xml");
    let names = [
        "pom.xml",
        "./pom.xml",
        &whole.to_string_lossy(),
        "UserService.java",
        "demo/UserController.java",
        "User.java",
        "src",
        "../pom.xml",
        "",
    ]
    .map(str::to_string);
    let found = f.search.named("project-1", &names);
    let mean = |name: &str| found.get(name).cloned();
    for name in &names[..3] {
        assert_eq!(mean(name).as_ref(), Some(&whole), "{name}");
    }
    let service = root.join("src/main/java/demo/UserService.java");
    assert_eq!(mean("UserService.java"), Some(service));
    assert!(mean("demo/UserController.java").is_some());
    assert_eq!(found.len(), 5);
    assert!(f.search.named("elsewhere", &names).is_empty());
}
