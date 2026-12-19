use std::path::Path;

use serde_json::json;

use super::entries;

#[test]
fn every_kind_of_change_is_marked_and_folders_stand_for_what_is_under_them() {
    let output = [
        "1 .M N... 100644 100644 100644 aaaa aaaa src/A.java",
        "1 A. N... 000000 100644 100644 0000 bbbb src/B.java",
        "2 R. N... 100644 100644 100644 cccc cccc R100 src/C.java",
        "src/Old.java",
        "u UU N... 100644 100644 100644 100644 dddd eeee ffff src/D.java",
        "? scratch/",
        "? notes.txt",
        "! target/",
        "",
    ]
    .join("\0");
    let root = Path::new("/w");
    let found = entries(root, &output);
    let kinds: Vec<(String, String, bool)> = found
        .iter()
        .map(|e| {
            (
                e["path"].as_str().unwrap_or_default().to_string(),
                e["kind"].as_str().unwrap_or_default().to_string(),
                e["folder"] == json!(true),
            )
        })
        .collect();
    let path = |p: &str| root.join(p).display().to_string();
    assert_eq!(
        kinds,
        [
            (path("src/A.java"), "modified".into(), false),
            (path("src/B.java"), "added".into(), false),
            (path("src/C.java"), "renamed".into(), false),
            (path("src/D.java"), "conflict".into(), false),
            (path("scratch"), "untracked".into(), true),
            (path("notes.txt"), "untracked".into(), false),
            (path("target"), "ignored".into(), true),
        ]
    );
}

#[test]
fn a_repository_s_marks_come_from_git() {
    let Ok(git) = crate::git::Git::located() else {
        return;
    };
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    let run = |args: &[&str]| {
        let mut all = vec![
            "-c",
            "user.name=Ann",
            "-c",
            "user.email=a@example.com",
            "-c",
            "commit.gpgsign=false",
        ];
        all.extend_from_slice(args);
        git.run(root, &all, None).expect("git")
    };
    run(&["init", "-q", "-b", "main"]);
    std::fs::write(root.join(".gitignore"), "target/\n").expect("ignore");
    std::fs::write(root.join("A.java"), "one\n").expect("a");
    run(&["add", "-A"]);
    run(&["commit", "-q", "-m", "First"]);
    std::fs::write(root.join("A.java"), "two\n").expect("a");
    std::fs::create_dir_all(root.join("target/classes")).expect("target");
    std::fs::write(root.join("target/classes/A.class"), "x").expect("class");
    std::fs::create_dir_all(root.join("scratch")).expect("scratch");
    std::fs::write(root.join("scratch/a.txt"), "a").expect("a");
    std::fs::write(root.join("scratch/b.txt"), "b").expect("b");
    let found = super::of_project(&git, root);
    let mut kinds: Vec<(String, String)> = found
        .iter()
        .map(|e| {
            let path = std::path::Path::new(e["path"].as_str().unwrap_or_default());
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            (name, e["kind"].as_str().unwrap_or_default().to_string())
        })
        .collect();
    kinds.sort();
    // An ignored or untracked folder is one mark, not one per file.
    assert_eq!(
        kinds,
        [
            ("A.java".to_string(), "modified".to_string()),
            ("scratch".to_string(), "untracked".to_string()),
            ("target".to_string(), "ignored".to_string()),
        ]
    );
}
