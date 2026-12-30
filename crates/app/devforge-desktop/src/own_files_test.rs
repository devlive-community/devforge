use std::fs;
use std::path::Path;

use devforge_vfs::{VfsChangeSet, VfsPath};

use super::*;

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let project = tempfile::tempdir().expect("project");
    for (path, text) in files {
        let file = project.path().join(path);
        fs::create_dir_all(file.parent().expect("parent")).expect("folder");
        fs::write(file, text).expect("write");
    }
    project
}

fn own(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    walk(
        root,
        |_| true,
        |path, _| {
            let inside = path.strip_prefix(root).expect("inside");
            found.push(inside.to_string_lossy().replace('\\', "/"));
            true
        },
    );
    found.sort();
    found
}

#[test]
fn dependencies_and_ignored_build_output_are_left_out() {
    let project = project(&[
        (".gitignore", "target/\n/web/dist\n.env\n.notes/\n"),
        (".git/config", ""),
        (".env", "A=1"),
        (".notes/plan.md", ""),
        ("src/build/Plan.java", ""),
        ("target/classes/A.class", ""),
        ("target/generated-sources/api/B.java", ""),
        ("web/.gitignore", "build\n"),
        ("web/build/x.js", ""),
        ("web/dist/y.js", ""),
        ("web/node_modules/lib/index.js", ""),
        ("docs/dist/kept.md", ""),
        ("copy/.git", "gitdir: /somewhere/.git/worktrees/copy\n"),
        ("copy/src/Again.java", ""),
        ("module/.git", "gitdir: ../.git/modules/module\n"),
        ("module/Part.java", ""),
    ]);
    let root = project.path();
    assert_eq!(
        own(root),
        [
            ".env",
            ".gitignore",
            ".notes/plan.md",
            "docs/dist/kept.md",
            "module/Part.java",
            "src/build/Plan.java",
            "target/generated-sources/api/B.java",
            "web/.gitignore",
        ]
    );
    for (path, left_out) in [
        ("target/classes/A.class", true),
        ("target", true),
        ("target/generated-sources/api/B.java", false),
        ("web/build/x.js", true),
        ("web/node_modules/lib/index.js", true),
        ("src/build/Plan.java", false),
        ("docs/dist/kept.md", false),
        ("src/A.java", false),
    ] {
        assert_eq!(is_left_out(root, &root.join(path)), left_out, "{path}");
    }
}

#[test]
fn languages_declare_more_folders() {
    let set = |names: &[&str]| names.iter().map(ToString::to_string).collect();
    let mut folders = Folders::default();
    folders.extend(&Folders {
        dependencies: set(&["toy_modules"]),
        output: set(&["_toy"]),
        generated: set(&["made"]),
    });
    let ignored = project(&[(".gitignore", "_toy/\n")]);
    let ruled = rules_at(ignored.path(), 0, &Rules::new());
    let left_out = |name: &str, rules: &Rules| folder_left_out(&[name.into()], rules, &folders);
    assert!(left_out("toy_modules", &Rules::new()));
    assert!(left_out("_toy", &ruled));
    assert!(!left_out("_toy", &Rules::new()), "Git does not ignore it");
    assert!(left_out("node_modules", &Rules::new()), "known anyway");
    assert!(folders.is_generated("made") && folders.is_generated("generated-sources"));
}

#[test]
fn builds_do_not_touch_the_projects_files() {
    let project = project(&[(".gitignore", "target/\n"), ("src/A.java", "")]);
    let at = |path: &str| VfsPath::from_local(&project.path().join(path)).expect("path");
    let built = VfsChangeSet {
        created: vec![at("target/classes/A.class")],
        ..VfsChangeSet::default()
    };
    assert!(!touches(project.path(), &built, false));
    let edited = VfsChangeSet {
        modified: vec![at("src/A.java")],
        ..VfsChangeSet::default()
    };
    assert!(touches(project.path(), &edited, false));
    assert!(!touches(project.path(), &edited, true), "the list stays");
    let ruled = VfsChangeSet {
        modified: vec![at(".gitignore")],
        ..VfsChangeSet::default()
    };
    assert!(touches(project.path(), &ruled, true));
}
