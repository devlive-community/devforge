use devforge_base::CancellationToken;

use super::*;

fn project() -> tempfile::TempDir {
    let temp = tempfile::tempdir().expect("temp");
    let write = |path: &str, text: &str| {
        let file = temp.path().join(path);
        std::fs::create_dir_all(file.parent().expect("folder")).expect("folders");
        std::fs::write(file, text).expect("file");
    };
    write(
        ".devforge/skills/release/SKILL.md",
        "---\nname: release\ndescription: \"How to release\"\n---\n\nTag it.\n",
    );
    write(".devforge/skills/hidden/SKILL.md", "Secret.\n");
    write(
        ".devforge/commands/review.md",
        "# Review a file\nLook at $ARGUMENTS closely.\n",
    );
    write(".devforge/commands/fix.md", "Fix it.\n");
    write(".devforge/commands/not a name.md", "x\n");
    write(
        ".devforge/agents/security.md",
        "---\nname: security\ndescription: Looks for holes\ntools: Read\n---\n\nTrust no input.\n",
    );
    temp
}

fn ignore() -> Ignore {
    Ignore::new([".devforge/skills/hidden/"])
}

fn folders() -> Vec<String> {
    crate::ai_folder::folders(None)
}

fn use_skill() -> UseSkill {
    let platform = devforge_base::PluginId::parse(crate::i18n::PLATFORM).expect("id");
    let settings = crate::settings::SettingsService::new(&platform, None).expect("settings");
    let store = devforge_store::Store::in_memory().expect("store");
    UseSkill(Arc::new(
        Egress::new(Arc::new(settings), Arc::new(store)).expect("egress"),
    ))
}

#[test]
fn the_folder_the_user_named_goes_before_the_other() {
    let temp = project();
    let commands = temp.path().join(".claude/commands");
    std::fs::create_dir_all(&commands).expect("folder");
    std::fs::write(commands.join("fix.md"), "Fix it the other way.\n").expect("file");
    let folders = crate::ai_folder::folders(Some(".claude"));
    let text = |typed: &str| {
        called(
            &Site {
                root: temp.path(),
                ignore: &ignore(),
                folders: &folders,
                personal: None,
                off: &[],
            },
            typed,
        )
        .map(|(file, _)| file)
    };
    assert_eq!(text("/fix").as_deref(), Some(".claude/commands/fix.md"));
    assert_eq!(
        text("/review").as_deref(),
        Some(".devforge/commands/review.md")
    );
}

#[test]
fn skills_and_commands_are_listed_with_what_they_are_for() {
    let temp = project();
    let found: Vec<(String, String, Kind)> = all(&Site {
        root: temp.path(),
        ignore: &ignore(),
        folders: &folders(),
        personal: None,
        off: &[],
    })
    .into_iter()
    .map(|e| (e.name, e.description, e.kind))
    .collect();
    assert_eq!(
        found,
        [
            ("explain".into(), String::new(), Kind::Builtin),
            ("fix".into(), "Fix it.".into(), Kind::Command),
            ("init".into(), String::new(), Kind::Builtin),
            ("investigate".into(), String::new(), Kind::Builtin),
            ("release".into(), "How to release".into(), Kind::Skill),
            ("review".into(), "Review a file".into(), Kind::Command),
            ("security".into(), "Looks for holes".into(), Kind::Agent),
            ("test".into(), String::new(), Kind::Builtin),
        ]
    );
    assert_eq!(
        listed(
            Kind::Skill,
            &Site {
                root: temp.path(),
                ignore: &ignore(),
                folders: &folders(),
                personal: None,
                off: &[]
            },
            &[]
        )
        .as_deref(),
        Some("\n- release: How to release")
    );
    assert_eq!(
        listed(
            Kind::Agent,
            &Site {
                root: temp.path(),
                ignore: &ignore(),
                folders: &folders(),
                personal: None,
                off: &[]
            },
            &[]
        )
        .as_deref(),
        Some("\n- security: Looks for holes")
    );
    let empty = tempfile::tempdir().expect("temp");
    assert_eq!(
        listed(
            Kind::Skill,
            &Site {
                root: empty.path(),
                ignore: &ignore(),
                folders: &folders(),
                personal: None,
                off: &[]
            },
            &[]
        ),
        None
    );
}

#[test]
fn a_call_stands_for_the_text_with_its_words() {
    let temp = project();
    let text = |typed: &str| {
        called(
            &Site {
                root: temp.path(),
                ignore: &ignore(),
                folders: &folders(),
                personal: None,
                off: &[],
            },
            typed,
        )
        .map(|(_, text)| text)
    };
    assert_eq!(
        text("/review src/a.rs").as_deref(),
        Some(
            "<instructions path=\".devforge/commands/review.md\">\n# Review a file\nLook at \
             src/a.rs closely.\n</instructions>"
        )
    );
    assert!(text("/fix the login").is_some_and(|t| t.contains("Fix it.\n\nthe login")));
    assert!(text("/release").is_some_and(|t| t.contains("\nTag it.\n")));
    let asked = text("/security the login").expect("agent");
    assert!(asked.contains("\"security\"") && asked.contains("\n\nthe login"));
    assert!(!asked.contains("Trust no input"));
    assert_eq!(
        agent(
            &Site {
                root: temp.path(),
                ignore: &ignore(),
                folders: &folders(),
                personal: None,
                off: &[]
            },
            "security"
        ),
        Some((
            ".devforge/agents/security.md".into(),
            "Trust no input.".into()
        ))
    );
    assert_eq!(
        agent(
            &Site {
                root: temp.path(),
                ignore: &ignore(),
                folders: &folders(),
                personal: None,
                off: &[]
            },
            "../x"
        ),
        None
    );
    let init = text("/init in English").expect("built in");
    assert!(init.contains("AGENTS.md") && init.contains("\n\nin English\n"));
    for other in [
        "/hidden",
        "/nothing",
        "/../../x",
        "/usr/bin is a folder",
        "fix",
    ] {
        assert_eq!(text(other), None, "{other}");
    }
}

#[test]
fn the_agent_reads_a_skill_by_name() {
    let temp = project();
    let (ignore, token) = (ignore(), CancellationToken::new());
    let run = |name: &str| {
        use_skill().run(
            &ToolCx {
                root: temp.path(),
                ignore: &ignore,
                token: &token,
                open_text: &|_| None,
                tell: &|_| {},
                sandbox: devforge_ai::Confinement::default(),
            },
            &json!({ "name": name }),
        )
    };
    let answer = run("release").expect("skill");
    assert!(answer.text.contains("Tag it."));
    assert_eq!(answer.files, [".devforge/skills/release/SKILL.md"]);
    for name in ["hidden", "../commands"] {
        assert_eq!(run(name).expect_err(name).code(), "ai.skill-unknown");
    }
}

#[test]
fn commands_in_folders_are_called_by_both() {
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    let file = root.join(".devforge/commands/git/tag.md");
    std::fs::create_dir_all(file.parent().expect("folder")).expect("folder");
    std::fs::write(&file, "Tag it.\n").expect("write");
    let folders = [".devforge".to_string()];
    let found = files(root, &Ignore::default(), &folders, Kind::Command);
    let (entry, path) = found.first().expect("command");
    assert_eq!(entry.name, "git:tag");
    assert_eq!(path, ".devforge/commands/git/tag.md");
    let text = |call: &str| {
        called(
            &Site {
                root,
                ignore: &Ignore::default(),
                folders: &folders,
                personal: None,
                off: &[],
            },
            call,
        )
    };
    assert!(text("/git:tag").expect("called").1.contains("Tag it."));
    for other in ["/git:..:tag", "/:tag", "/git/tag"] {
        assert_eq!(text(other), None, "{other}");
    }
}

#[test]
fn what_is_turned_off_is_neither_listed_nor_called() {
    let temp = project();
    let (ignore, folders) = (ignore(), folders());
    let off = [Kind::Skill, Kind::Command, Kind::Agent]
        .into_iter()
        .zip(["release", "review", "security"])
        .map(|(kind, name)| temp.path().join(&folders[0]).join(file_in(kind, name)))
        .collect::<Vec<_>>();
    let site = Site {
        root: temp.path(),
        ignore: &ignore,
        folders: &folders,
        personal: None,
        off: &off,
    };
    assert_eq!(listed(Kind::Skill, &site, &[]), None);
    assert_eq!(listed(Kind::Agent, &site, &[]), None);
    assert_eq!(agent(&site, "security"), None);
    let names: Vec<_> = all(&site).into_iter().map(|e| (e.name, e.kind)).collect();
    assert!(names.contains(&("fix".into(), Kind::Command)));
    assert!(
        names.contains(&("review".into(), Kind::Builtin)),
        "what every project has takes its place"
    );
    assert!(!names.iter().any(|(name, _)| name == "release"));
    assert_eq!(called(&site, "/release"), None);
    // The settings still list them, to turn them on again.
    assert_eq!(files(temp.path(), &ignore, &folders, Kind::Skill).len(), 1);
}
