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

#[test]
fn rules_bring_along_the_files_they_name() {
    let temp = project();
    let root = temp.path();
    let write = |path: &str, text: &str| std::fs::write(root.join(path), text).expect("write");
    std::fs::create_dir_all(root.join("docs/more")).expect("folders");
    write(
        FILE,
        "See @docs/style.md, and (@docs/more/tests.md).\n`@docs/no.md` and mail me@docs/no.md\n\
         ```\n@docs/no.md\n```\n@secret/AGENTS.md @gone.md @../outside.md @docs\n",
    );
    write("docs/no.md", "Not this.\n");
    // Relative to where it is said, and around in a circle.
    write(
        "docs/style.md",
        "Short names. @more/tests.md @../AGENTS.md\n",
    );
    write("docs/more/tests.md", "Test it.\n");
    let outside = root.parent().expect("parent").join("outside.md");
    assert!(!outside.exists());
    let (rules, told) = of_project(root, &Ignore::new(["secret/"]), &folders(None));
    assert_eq!(told, [FILE, "docs/style.md", "docs/more/tests.md"]);
    let rules = rules.expect("rules");
    assert!(
        rules.contains("<instructions path=\"docs/more/tests.md\">\nTest it.\n</instructions>")
    );
    assert!(
        !rules.contains("Not this") && !rules.contains("Hidden"),
        "{rules}"
    );
}

#[cfg(unix)]
#[test]
fn a_named_file_that_leads_out_of_the_project_stays_there() {
    let temp = project();
    let elsewhere = tempfile::tempdir().expect("temp");
    std::fs::write(elsewhere.path().join("key"), "private\n").expect("write");
    std::os::unix::fs::symlink(elsewhere.path().join("key"), temp.path().join("link.md"))
        .expect("link");
    let absolute = elsewhere.path().join("key");
    std::fs::write(
        temp.path().join(FILE),
        format!("@link.md @{}\n", absolute.display()),
    )
    .expect("rules");
    let (_, told) = of_project(temp.path(), &Ignore::default(), &folders(None));
    assert_eq!(told, [FILE]);
}
