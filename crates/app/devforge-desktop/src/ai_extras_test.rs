use super::*;

fn write(root: &Path, path: &str, text: &str) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().expect("folder")).expect("folders");
    std::fs::write(file, text).expect("file");
}

fn names(items: &[Item]) -> Vec<(Part, &str)> {
    items
        .iter()
        .map(|item| (item.part, item.name.as_str()))
        .collect()
}

#[test]
fn a_project_shows_what_the_agent_finds_there() {
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    write(root, "AGENTS.md", "# How we work\n");
    write(root, ".devforge/skills/ship/SKILL.md", "How to ship\n");
    write(root, ".devforge/memory/ports.md", "The ports\n");
    write(root, ".claude/skills/draw/SKILL.md", "How to draw\n");
    write(root, ".claude/agents/reader.md", "Reads\n");
    let (ignore, folders) = (Ignore::default(), crate::ai_folder::folders(None));
    let found = of_project(root, &ignore, &folders);
    assert_eq!(
        names(&found),
        [
            (Part::Rules, "AGENTS.md"),
            (Part::Skill, "ship"),
            (Part::Memory, "ports")
        ]
    );
    assert_eq!(found[1].path, root.join(".devforge/skills/ship/SKILL.md"));
    assert_eq!(
        elsewhere(root, &ignore, &folders),
        [Elsewhere {
            folder: ".claude".into(),
            count: 2
        }]
    );
    // Chosen, that folder is no longer elsewhere, and DevForge's own still counts.
    let folders = crate::ai_folder::folders(Some(".claude"));
    assert!(elsewhere(root, &ignore, &folders).is_empty());
    let found = of_project(root, &ignore, &folders);
    let skills = found.iter().filter(|item| item.part == Part::Skill);
    assert_eq!(skills.count(), 2);
}

#[test]
fn a_new_one_is_found_and_none_is_replaced() {
    let temp = tempfile::tempdir().expect("temp");
    let folder = temp.path().join(".devforge");
    let make = |part, name: &str| make(&folder, part, name, "What\nfor", "Do it.");
    let file = make(Part::Skill, "ship").expect("made");
    assert_eq!(file, folder.join("skills/ship/SKILL.md"));
    let text = std::fs::read_to_string(&file).expect("text");
    assert_eq!(
        text,
        "---\nname: ship\ndescription: What for\n---\n\nDo it.\n"
    );
    make(Part::Agent, "ship").expect("another kind");
    let code = |part, name: &str| make(part, name).expect_err(name).code().to_string();
    assert_eq!(code(Part::Skill, "ship"), "ai.extra-exists");
    for name in ["", "../x", "a b"] {
        assert_eq!(code(Part::Command, name), "ai.extra-name");
    }
    assert_eq!(code(Part::Rules, "x"), "ai.extra-name");
}

#[test]
fn a_skill_from_elsewhere_comes_with_its_files() {
    let temp = tempfile::tempdir().expect("temp");
    let folder = temp.path().join("mine");
    write(temp.path(), "My skill/SKILL.md", "How\n");
    write(temp.path(), "My skill/scripts/a.sh", "true\n");
    write(temp.path(), "My skill/.git/HEAD", "x\n");
    write(temp.path(), "other/readme.md", "x\n");
    let from = temp.path().join("My skill");
    let file = take_over(&folder, &from).expect("taken");
    assert_eq!(file, folder.join("skills/My-skill/SKILL.md"));
    assert!(folder.join("skills/My-skill/scripts/a.sh").is_file());
    assert!(!folder.join("skills/My-skill/.git").exists());
    let code = |from: &Path| take_over(&folder, from).expect_err("no").code().to_string();
    assert_eq!(code(&from), "ai.extra-exists");
    assert_eq!(code(&temp.path().join("other")), "ai.extra-no-skill");
}
