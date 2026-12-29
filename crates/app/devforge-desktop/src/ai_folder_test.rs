use super::*;

fn write(root: &Path, path: &str, text: &str) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().expect("folder")).expect("folders");
    std::fs::write(file, text).expect("file");
}

#[test]
fn only_a_folder_inside_the_project_is_taken() {
    for (typed, folder) in [
        (".claude", Some(".claude")),
        (" ./tools\\agent/ ", Some("tools/agent")),
        ("", None),
        ("/etc", None),
        ("C:\\agent", None),
        ("../other", None),
        (".git/hooks", None),
        ("a*", None),
    ] {
        assert_eq!(cleaned(typed).as_deref(), folder, "{typed}");
    }
    assert_eq!(folders(None), [DEFAULT]);
    assert_eq!(folders(Some("../x")), [DEFAULT]);
    assert_eq!(folders(Some(".claude")), [".claude", DEFAULT]);
}

#[test]
fn markdown_of_an_ignored_folder_is_read_but_no_keys() {
    let mut ignore = Ignore::default();
    ignore.add(".claude/\nCLAUDE.md\n");
    ignore.add(&taken_back(&folders(Some(".claude"))));
    for path in [
        "CLAUDE.md",
        ".claude/CLAUDE.md",
        ".claude/memory/plan.md",
        ".claude/skills/release/run.sh",
    ] {
        assert!(!ignore.ignores(path), "{path}");
    }
    for path in [
        ".claude/settings.local.json",
        ".claude/skills/release/.env",
        ".claude/skills/release/a.pem",
    ] {
        assert!(ignore.ignores(path), "{path}");
    }
}

#[test]
fn the_memory_is_told_by_its_index_or_its_files() {
    let temp = tempfile::tempdir().expect("temp");
    let (root, ignore) = (temp.path(), Ignore::default());
    let (text, file) = memory(root, &ignore, ".claude");
    assert!(text.contains(".claude/memory") && text.ends_with("Nothing is remembered yet."));
    assert_eq!(file, None);
    write(root, ".claude/memory/style.md", "Tabs.\n");
    assert!(
        memory(root, &ignore, ".claude")
            .0
            .ends_with("It holds: style.md.")
    );
    write(root, ".claude/memory/MEMORY.md", "- [Style](style.md)\n");
    let (text, file) = memory(root, &ignore, ".claude");
    assert!(text.contains("\n- [Style](style.md)\n"));
    assert_eq!(file.as_deref(), Some(".claude/memory/MEMORY.md"));
}

#[test]
fn a_look_counts_what_is_there_and_finds_other_folders() {
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    write(root, ".claude/commands/fix.md", "Fix.\n");
    write(root, ".claude/skills/release/SKILL.md", "Tag.\n");
    write(root, ".claude/commands/git/tag.md", "Tag.\n");
    write(root, ".claude/memory/features/a/b.md", "B.\n");
    write(root, ".claude/memory/plan.md", "P.\n");
    write(root, ".claude/memory/.git/no.md", "N.\n");
    write(root, ".helper/memory/a.md", "A.\n");
    write(root, ".other/a.md", "A.\n");
    let found = look(Some(root), ".claude/");
    assert_eq!(found.folder.as_deref(), Some(".claude"));
    assert_eq!((found.commands, found.skills, found.memory), (2, 1, 2));
    assert!(
        memory(root, &Ignore::default(), ".claude")
            .0
            .ends_with("It holds: plan.md, features/a/b.md.")
    );
    let choices: Vec<(&str, bool)> = found
        .choices
        .iter()
        .map(|choice| (choice.value.as_str(), choice.exists))
        .collect();
    assert_eq!(
        choices,
        [
            (".devforge", false),
            (".claude", true),
            (".codex", false),
            (".agents", false),
            (".helper", true)
        ]
    );
    assert_eq!(look(Some(root), "../x").folder, None);
    assert!(!look(None, ".claude").exists);
}
