use super::*;
use crate::ai_folder::folders;

fn project() -> tempfile::TempDir {
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    std::fs::create_dir_all(root.join("web/src")).expect("folders");
    std::fs::create_dir_all(root.join("secret")).expect("folders");
    std::fs::write(root.join(FILE), "Use tabs.\n").expect("rules");
    std::fs::write(root.join("web").join(FILE), "Use spaces.\n").expect("rules");
    std::fs::write(root.join("secret").join(FILE), "Hidden.\n").expect("rules");
    temp
}

#[test]
fn the_rules_of_the_project_and_of_folders_are_told_once() {
    let temp = project();
    let ignore = Ignore::new(["secret/"]);
    let rules = of_project(temp.path(), &ignore, &folders(None))
        .0
        .expect("rules");
    assert_eq!(
        rules,
        "<instructions path=\"AGENTS.md\">\nUse tabs.\n</instructions>"
    );
    let mut told = Told::new(&folders(None));
    told.touch(
        temp.path(),
        &ignore,
        ["top.txt", "web/src/a.ts", "secret/b.txt"],
    );
    let found = told.take();
    assert_eq!(
        found,
        [Block::text(
            "<instructions path=\"web/AGENTS.md\">\nUse spaces.\n</instructions>"
        )]
    );
    told.touch(temp.path(), &ignore, ["web/src/b.ts"]);
    assert!(told.take().is_empty());
}

#[test]
fn a_project_without_rules_or_with_empty_ones_has_none() {
    let temp = tempfile::tempdir().expect("temp");
    assert_eq!(
        of_project(temp.path(), &Ignore::default(), &folders(None)).0,
        None
    );
    std::fs::write(temp.path().join(FILE), " \n").expect("rules");
    assert_eq!(
        of_project(temp.path(), &Ignore::default(), &folders(None)).0,
        None
    );
}

#[test]
fn rules_written_for_another_agent_count_where_its_folder_is_chosen() {
    let temp = project();
    let root = temp.path();
    std::fs::create_dir_all(root.join(".claude")).expect("folders");
    std::fs::write(root.join(".claude/CLAUDE.md"), "Test first.\n").expect("rules");
    std::fs::write(root.join("web/CLAUDE.md"), "Two spaces.\n").expect("rules");
    let ignore = Ignore::default();
    let (_, files) = of_project(root, &ignore, &folders(None));
    assert_eq!(files, [FILE]);
    let claude = folders(Some(".claude"));
    let (rules, files) = of_project(root, &ignore, &claude);
    assert_eq!(files, [FILE, ".claude/CLAUDE.md"]);
    assert!(
        rules.is_some_and(|rules| rules.contains("Use tabs.") && rules.contains("Test first."))
    );
    let mut told = Told::new(&claude);
    told.touch(root, &ignore, ["web/src/a.ts"]);
    assert_eq!(told.take().len(), 2);
}
