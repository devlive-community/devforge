use devforge_base::CancellationToken;

use super::*;

fn write(root: &Path, path: &str, text: &str) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().expect("folder")).expect("folders");
    std::fs::write(file, text).expect("file");
}

fn egress(own: &Path) -> Arc<Egress> {
    let platform = devforge_base::PluginId::parse(crate::i18n::PLATFORM).expect("id");
    let settings = crate::settings::SettingsService::new(&platform, None).expect("settings");
    let store = devforge_store::Store::in_memory().expect("store");
    let egress = Egress::new(Arc::new(settings), Arc::new(store)).expect("egress");
    egress.set_personal(Defaults {
        own: Some(own.to_path_buf()),
        home: None,
    });
    Arc::new(egress)
}

fn run(tool: &dyn AgentTool, root: &Path, input: &Value) -> Result<ToolAnswer> {
    let cx = ToolCx {
        root,
        token: &CancellationToken::new(),
        ignore: &Ignore::default(),
        open_text: &|_| None,
        tell: &|_| {},
        sandbox: devforge_ai::Confinement::default(),
    };
    tool.run(&cx, input)
}

#[test]
fn the_folder_is_the_users_choice() {
    let temp = tempfile::tempdir().expect("temp");
    let home = temp.path().to_path_buf();
    std::fs::create_dir(home.join(".codex")).expect("folder");
    let defaults = Defaults {
        own: Some(home.join("own")),
        home: Some(home.clone()),
    };
    assert_eq!(defaults.folder(" "), Some(home.join("own")));
    assert_eq!(defaults.folder("~/.claude"), Some(home.join(".claude")));
    assert_eq!(defaults.folder("some/where"), None);
    let looked = look(&defaults, "some/where");
    assert!(looked.folder.is_none() && !looked.exists);
    assert_eq!(looked.choices, [home.join(".codex")]);
}

#[test]
fn what_the_user_has_counts_after_the_project() {
    let (mine, project) = (
        tempfile::tempdir().expect("temp"),
        tempfile::tempdir().expect("temp"),
    );
    write(mine.path(), "AGENTS.md", "Answer briefly.\n");
    write(mine.path(), "commands/tidy.md", "Tidy my way.\n");
    write(mine.path(), "commands/fix.md", "Fix my way.\n");
    write(
        mine.path(),
        "skills/ship/SKILL.md",
        "How to ship\n\nSee steps.md.\n",
    );
    write(mine.path(), "skills/ship/steps.md", "One, two.\n");
    write(mine.path(), "skills/ship/.env", "KEY=1\n");
    write(
        project.path(),
        ".devforge/commands/fix.md",
        "Fix its way.\n",
    );
    let personal = Personal::new(mine.path().to_path_buf());
    let (rules, told) = personal.rules();
    assert!(rules.expect("rules").contains("Answer briefly."));
    assert_eq!(told, ["personal:AGENTS.md"]);

    let (ignore, folders) = (Ignore::default(), crate::ai_folder::folders(None));
    let file = |typed: &str| {
        crate::ai_skills::called(
            &crate::ai_skills::Site {
                root: project.path(),
                ignore: &ignore,
                folders: &folders,
                personal: Some(&personal),
                off: &[],
            },
            typed,
        )
        .map(|(file, _)| file)
    };
    assert_eq!(file("/tidy").as_deref(), Some("personal:commands/tidy.md"));
    assert_eq!(file("/fix").as_deref(), Some(".devforge/commands/fix.md"));
    let parts: Vec<(Part, String)> = personal
        .items()
        .into_iter()
        .map(|item| (item.part, item.name))
        .collect();
    assert_eq!(
        parts,
        [
            (Part::Rules, "AGENTS.md".to_string()),
            (Part::Command, "fix".into()),
            (Part::Command, "tidy".into()),
            (Part::Skill, "ship".into()),
        ]
    );
    let skill = personal.items().pop().expect("skill");
    assert_eq!(
        crate::ai_extras::whole(skill),
        mine.path().join("skills/ship")
    );

    let tool = crate::ai_skills::UseSkill(egress(mine.path()));
    let read = |file: &str| {
        run(
            &tool,
            project.path(),
            &json!({ "name": "ship", "file": file }),
        )
    };
    let steps = read("steps.md").expect("steps");
    assert!(steps.text.contains("One, two."));
    assert_eq!(steps.files, ["personal:skills/ship/steps.md"]);
    for outside in ["../../AGENTS.md", ".env", "none.md"] {
        assert_eq!(
            read(outside).expect_err(outside).code(),
            "ai.tool-not-found"
        );
    }
}

#[test]
fn something_is_remembered_and_forgotten() {
    let temp = tempfile::tempdir().expect("temp");
    let egress = egress(&temp.path().join("agent"));
    let (remember, recall) = (Remember(Arc::clone(&egress)), Recall(Arc::clone(&egress)));
    assert_eq!(remember.spec().risk, Risk::Execute);
    let told = || egress.personal().expect("folder").memory();
    assert!(told().1.is_empty());
    let text = "Likes small commits\n\nOne thing each.\n";
    let input = json!({ "name": "commits", "text": text });
    run(&remember, temp.path(), &input).expect("remember");
    let (listed, files) = told();
    assert!(listed.contains("- commits: Likes small commits"));
    assert_eq!(files, ["personal:memory/commits.md"]);
    let name = json!({ "name": "commits" });
    assert_eq!(run(&recall, temp.path(), &name).expect("recall").text, text);
    let input = json!({ "name": "commits", "text": "" });
    run(&remember, temp.path(), &input).expect("forget");
    assert_eq!(
        run(&recall, temp.path(), &name).expect_err("gone").code(),
        "ai.memory-unknown"
    );
    let outside = json!({ "name": "../x", "text": "y" });
    assert_eq!(
        run(&remember, temp.path(), &outside)
            .expect_err("path")
            .code(),
        "ai.tool-input-invalid"
    );
}
