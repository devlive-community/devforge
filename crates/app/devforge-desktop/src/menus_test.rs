use std::sync::Arc;

use devforge_base::PluginId;
use devforge_core::MenuNode;
use devforge_i18n::PackTarget;
use devforge_plugin_manager::LanguagePack;
use semver::{Version, VersionReq};

use super::Menus;
use crate::documents::Documents;
use crate::i18n::{PLATFORM, Translations};
use crate::testing::{FakeShell, projects};

fn menus(shell: &Arc<FakeShell>) -> (Menus, Arc<Translations>) {
    let translations = Arc::new(Translations::new(vec!["en-US".into()]).expect("translations"));
    let menus = Menus::new(
        Arc::clone(&translations),
        Arc::new(projects(shell)),
        Arc::new(Documents::new().expect("documents")),
        Arc::default(),
    )
    .expect("menus");
    menus.set_zoom(|_| Ok(())).expect("zoom");
    (menus, translations)
}

/// `Text`, `(Text)` when disabled, `-` for separators, `Text[…]` for submenus.
fn shape(nodes: &[MenuNode]) -> String {
    nodes
        .iter()
        .map(|node| match node {
            MenuNode::Action { text, enabled, .. } if *enabled => text.clone(),
            MenuNode::Action { text, .. } => format!("({text})"),
            MenuNode::Separator => "-".into(),
            MenuNode::Submenu { text, children, .. } => format!("{text}[{}]", shape(children)),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn every_window_has_file_edit_and_window_menus() {
    let shell = Arc::new(FakeShell::default());
    let (menus, _) = menus(&shell);
    let quit = if cfg!(target_os = "macos") {
        ""
    } else {
        " - Exit"
    };
    assert_eq!(
        shape(&menus.main_menu("welcome")),
        format!(
            "File[Open… - Settings… Plugins… Manage License… Check for Updates… Import Settings… Export Settings…{quit}] Edit[Undo Redo - Cut Copy Paste - Select All] Navigate[Search Everywhere…] Window[Minimize Zoom - Zoom In Zoom Out Reset Zoom]"
        )
    );
    assert_eq!(
        shape(&menus.main_menu("project-1")),
        format!(
            "File[Open… Add Project to This Window… Open File… - New Scratch File… Scratch Files… - Save All - Settings… Plugins… Manage License… Check for Updates… Import Settings… Export Settings… - Close Tab Reopen Closed Tab Close Project{quit}] Edit[Undo Redo - Cut Copy Copy as Picture… Paste Paste from History… - Select All Expand Selection Shrink Selection Select Next Occurrence - Toggle Line Comment Toggle Block Comment Duplicate Line Delete Line Move Line Up Move Line Down - Find… Replace… Find Next Find Previous Find in Files… Replace in Files… - Show Quick Fixes… Generate… Surround With… Reformat Code - Compare With File… Compare With Clipboard Compare With Folder… - Lines and Names[Join Lines Sort Lines Remove Duplicate Lines Toggle Case Switch Naming Style] AI[Edit with AI… Explain with AI Write Documentation with AI Fix with AI Generate Tests with AI] Macros[Start or Stop Recording Play Last Macro Macros…]] Navigate[Search Everywhere… Class… File… Symbol… Line… File Structure… Select in Project View - Recent Files… Toggle Bookmark Bookmarks… - Declaration Implementations Type Declaration Find Usages Type Hierarchy Call Hierarchy Quick Documentation Parameter Info - Next Change Previous Change] Refactor[Rename… Move… Inline… Change Signature… Safe Delete… Pull Members Up… Push Members Down… - Extract[Variable… Constant… Field… Parameter… Method…] - Undo Refactoring] Run[Run Debug Run Current File Debug Current File Stop - Build Project Build Module of Current File Rebuild Project Clean Project Inspect Code Check Project - Resume Program Pause Program Step Over Step Into Step Out Reload Changed Code - Toggle Line Breakpoint - Edit Configurations… Show Pasted Output…] Window[Minimize Zoom - Split Right Split Down Annotate - Preview[Show or Hide Preview Editor Only Side by Side Editor above Preview Preview Only Use This Layout for Files of This Type] - Focus Mode - Zoom In Zoom Out Reset Zoom]"
        )
    );
}

#[test]
fn menu_texts_follow_the_language() {
    let shell = Arc::new(FakeShell::default());
    let (menus, translations) = menus(&shell);
    let notified = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = Arc::clone(&notified);
    menus.observe(move || seen.store(true, std::sync::atomic::Ordering::SeqCst));
    let weak = Arc::new(menus);
    let observer = Arc::downgrade(&weak);
    translations.observe(move || {
        if let Some(menus) = observer.upgrade() {
            menus.changed();
        }
    });
    translations.add_pack(LanguagePack {
        id: PluginId::parse("org.devlive.devforge.lang-pack.zh-cn").expect("id"),
        version: Version::new(1, 0, 0),
        locale: "zh-CN".into(),
        native_name: "简体中文".into(),
        targets: vec![PackTarget {
            plugin: PluginId::parse(PLATFORM).expect("platform"),
            version: VersionReq::STAR,
            messages: [("menu.file", "文件"), ("action.openProject", "打开…")]
                .into_iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        }],
    });
    translations
        .set_preference(Some("zh-CN".into()))
        .expect("chinese");
    assert!(notified.load(std::sync::atomic::Ordering::SeqCst));
    let menu = weak.main_menu("welcome");
    assert!(shape(&menu).starts_with("文件[打开…"), "{}", shape(&menu));
    // Untranslated entries stay English.
    assert!(shape(&menu).contains("Edit["));
}

#[test]
fn runs_commands_for_the_window_and_leaves_roles_to_the_drawer() {
    let shell = Arc::new(FakeShell::default());
    let (menus, _) = menus(&shell);
    menus
        .run("project-3", "platform.closeProject")
        .expect("close");
    assert_eq!(*shell.closed.lock().expect("closed"), ["project-3"]);

    let result = menus.run("welcome", "platform.openProject").expect("open");
    assert_eq!(result, serde_json::json!({ "project": null }));

    assert_eq!(
        menus
            .run("welcome", "platform.copy")
            .expect_err("role")
            .code(),
        "menu.action.has-role"
    );
    // Chosen in the system's menu bar, it is the page's.
    menus.run_native("welcome", "platform.undo").expect("undo");
    menus
        .run_native("project-3", "platform.closeProject")
        .expect("close");
    assert_eq!(shell.closed.lock().expect("closed").len(), 2);
    assert_eq!(
        menus.run("welcome", "nope").expect_err("unknown").code(),
        "menu.action.not-found"
    );
}

#[test]
fn platform_texts_name_the_application() {
    let shell = Arc::new(FakeShell::default());
    let (menus, _) = menus(&shell);
    assert_eq!(
        menus.platform_text("appMenu.quit", "DevForge"),
        "Quit DevForge"
    );
    assert_eq!(
        menus.platform_text("no.such.key", "DevForge"),
        "no.such.key"
    );
}

#[test]
fn a_plugin_runs_only_its_own_commands_when_asked_so() {
    let shell = Arc::new(FakeShell::default());
    let (menus, _) = menus(&shell);
    let platform = PluginId::parse(PLATFORM).expect("platform");
    let other = PluginId::parse("org.devlive.devforge.maven").expect("maven");
    // A platform command, run for the platform.
    menus
        .run_command(
            "welcome",
            "platform.window.close",
            serde_json::Value::Null,
            Some(&platform),
        )
        .expect("own command");
    let refused = menus
        .run_command(
            "welcome",
            "platform.window.close",
            serde_json::Value::Null,
            Some(&other),
        )
        .expect_err("someone else's");
    assert_eq!(refused.code(), "command.not-owned");
    let missing = menus
        .run_command(
            "welcome",
            "maven.nothing",
            serde_json::Value::Null,
            Some(&other),
        )
        .expect_err("missing");
    assert_eq!(missing.code(), "command.not-found");
    // Without an owner the window may run any command.
    menus
        .run_command(
            "welcome",
            "platform.window.close",
            serde_json::Value::Null,
            None,
        )
        .expect("any");
}

#[test]
fn file_items_open_in_the_window_s_editors() {
    let shell = Arc::new(FakeShell::default());
    let (menus, _) = menus(&shell);
    let item = serde_json::json!({"item": {"path": "/w/App.java", "kind": "file"}});
    menus
        .run_command("project-1", super::PREVIEW_FILE, item, None)
        .expect("preview");
    let folder = serde_json::json!({"item": {"path": "/w/src", "kind": "dir"}});
    menus
        .run_command("project-1", super::OPEN_FILE_ITEM, folder, None)
        .expect("folders are ignored");
    let error = menus
        .run_command(
            "project-1",
            super::OPEN_FILE_ITEM,
            serde_json::json!({"item": {}}),
            None,
        )
        .expect_err("no path");
    assert_eq!(error.code(), "menu.item.no-path");
}

fn keys(view: &super::KeymapView, id: &str) -> (Vec<String>, bool) {
    let action = view
        .actions
        .iter()
        .find(|action| action.id == id)
        .expect("action");
    (action.keybindings.clone(), action.customized)
}

#[test]
fn the_user_rebinds_actions_and_sees_conflicts() {
    let shell = Arc::new(FakeShell::default());
    let (menus, _) = menus(&shell);
    let dir = tempfile::tempdir().expect("dir");
    let file = dir.path().join("keymap.json");
    menus.load_keymap(file.clone()).expect("load");
    let (save, open) = if cfg!(target_os = "macos") {
        ("Cmd+S", "Cmd+O")
    } else {
        ("Ctrl+S", "Ctrl+O")
    };

    let view = menus.keymap_view("project-1");
    assert_eq!(
        keys(&view, "platform.saveAll"),
        (vec![save.to_string()], false)
    );
    // Roles are the system's and not listed.
    assert!(
        view.actions
            .iter()
            .all(|action| action.id != "platform.copy")
    );
    assert!(view.conflicts.is_empty());

    // Rebinding: written canonically, saved, shown in the menu.
    menus
        .set_keybindings("platform.saveAll", &["ctrl+alt+s".into(), "F2".into()])
        .expect("set");
    let view = menus.keymap_view("project-1");
    assert_eq!(
        keys(&view, "platform.saveAll"),
        (vec!["Ctrl+Alt+S".to_string(), "F2".to_string()], true)
    );
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&file).expect("file")).expect("json");
    assert_eq!(saved["platform.saveAll"][0], "Ctrl+Alt+S");

    // A chord whose first keystroke another action has clashes with it.
    let chord = format!("{open} K");
    menus
        .set_keybindings("platform.splitRight", std::slice::from_ref(&chord))
        .expect("set");
    let view = menus.keymap_view("project-1");
    assert_eq!(view.conflicts.len(), 1);
    assert_eq!(view.conflicts[0].sequence, open);
    assert_eq!(
        view.conflicts[0].actions,
        ["platform.openProject", "platform.splitRight"]
    );
    // What the page carries out: only actions available in the window.
    let bindings = menus.bindings("welcome");
    assert!(bindings.iter().any(|b| b.action == "platform.openProject"));
    assert!(bindings.iter().all(|b| b.action != "platform.splitRight"));

    // Setting the defaults forgets the user's bindings; reset forgets all.
    menus
        .set_keybindings("platform.saveAll", &[save.to_string()])
        .expect("set");
    assert!(!keys(&menus.keymap_view("project-1"), "platform.saveAll").1);
    menus.reset_keybindings(None).expect("reset");
    assert!(menus.keymap_view("project-1").conflicts.is_empty());

    // Invalid keys and unknown or system actions are refused.
    let error = menus
        .set_keybindings("platform.saveAll", &["Ctrl+Nope".into()])
        .expect_err("invalid");
    assert_eq!(error.code(), "keymap.keystroke.invalid");
    let error = menus
        .set_keybindings("platform.copy", &["F3".into()])
        .expect_err("role");
    assert_eq!(error.code(), "menu.action.not-found");

    // A keymap file that does not parse is reported and never overwritten.
    std::fs::write(&file, "{").expect("write");
    let (other, _) = self::menus(&shell);
    assert_eq!(
        other.load_keymap(file.clone()).expect_err("bad").code(),
        "keymap.file.invalid"
    );
    other.reset_keybindings(None).expect("reset");
    assert_eq!(std::fs::read_to_string(&file).expect("file"), "{");
}

#[test]
fn the_menu_bar_runs_only_single_keystrokes_it_knows() {
    use super::menu_accelerator;
    assert_eq!(menu_accelerator("Cmd+Shift+O"), Some("Cmd+Shift+O"));
    assert_eq!(menu_accelerator("Ctrl+K Ctrl+C"), None);
    assert_eq!(menu_accelerator("Ctrl+Plus"), None);

    let shell = Arc::new(FakeShell::default());
    let (menus, _) = menus(&shell);
    let dir = tempfile::tempdir().expect("dir");
    menus
        .load_keymap(dir.path().join("keymap.json"))
        .expect("load");
    menus
        .set_keybindings("platform.saveAll", &["Ctrl+K S".into()])
        .expect("set");
    let bindings = menus.bindings("project-1");
    let save = bindings
        .iter()
        .find(|b| b.action == "platform.saveAll")
        .expect("save");
    // A chord is the page's to carry out, even where the menu bar runs the others.
    assert_eq!(save.sequence, "Ctrl+K S");
    assert!(!save.native);
    let open = bindings
        .iter()
        .find(|b| b.action == "platform.openProject")
        .expect("open");
    assert_eq!(open.native, cfg!(target_os = "macos"));
}

#[test]
fn context_menus_show_what_fits_where_they_were_opened() {
    let shell = Arc::new(FakeShell::default());
    let (menus, _) = menus(&shell);
    let none = serde_json::Map::new();
    assert_eq!(
        shape(&menus.context_menu("project-1", super::EDITOR_POPUP, &none)),
        "Cut Copy Copy as Picture… Paste Compare With Clipboard - Declaration Implementations Find Usages Toggle Bookmark - Refactor[Rename… Move… Inline… Change Signature… Safe Delete… Pull Members Up… Push Members Down… Extract[Variable… Constant… Field… Parameter… Method…]] - Generate… Surround With… Reformat Code - AI[Edit with AI… Explain with AI Write Documentation with AI Fix with AI Generate Tests with AI] - Run Current File Debug Current File - Annotate Roll Back Lines"
    );
    assert_eq!(
        shape(&menus.context_menu("project-1", super::EDITOR_TAB_POPUP, &none)),
        "Close Tab Close Other Tabs Close Tabs to the Right Close All Tabs Reopen Closed Tab - Open With… Select in Project View Compare With File… Compare With Clipboard Copy Path - Split Right Split Down"
    );
    // Copy Path needs nothing; the file actions need a file.
    assert_eq!(
        shape(&menus.context_menu("project-1", super::PROJECT_VIEW_POPUP, &none)),
        "Open With… Compare With File… Compare With Clipboard Compare With Folder… Copy Path"
    );
    let mut file = serde_json::Map::new();
    file.insert("item.path".into(), serde_json::json!("/w/App.java"));
    let reveal = if cfg!(target_os = "macos") {
        "Reveal in Finder"
    } else if cfg!(windows) {
        "Show in Explorer"
    } else {
        "Open Containing Folder"
    };
    assert_eq!(
        shape(&menus.context_menu("project-1", super::PROJECT_VIEW_POPUP, &file)),
        format!(
            "New[File… Folder… - Edit File Templates…] - Cut Copy Paste Rename… Delete… - Refactor[Move…] - Open With… Compare With File… Compare With Clipboard Compare With Folder… {reveal} Copy Path"
        )
    );
    // Nothing of a project's in the welcome window.
    assert_eq!(
        shape(&menus.context_menu("welcome", super::EDITOR_TAB_POPUP, &none)),
        ""
    );
}

#[test]
fn context_menu_actions_get_what_the_menu_was_opened_on() {
    let shell = Arc::new(FakeShell::default());
    let (menus, _) = menus(&shell);
    let mut keys = serde_json::Map::new();
    keys.insert("item.path".into(), serde_json::json!("/w/App.java"));
    // A context menu's keys cannot make it another window.
    keys.insert("window.kind".into(), serde_json::json!("project"));
    let args = serde_json::json!({ "path": "/w/App.java" });
    assert_eq!(
        menus
            .run_with("welcome", "platform.copyPath", args.clone(), &keys)
            .expect_err("not in the welcome window")
            .code(),
        "menu.action.unavailable"
    );
    menus
        .run_with("project-1", "platform.copyPath", args, &keys)
        .expect("copy");
}

#[test]
fn template_entries_tell_their_command_which_template_they_are() {
    let shell = Arc::new(FakeShell::default());
    let (menus, _) = menus(&shell);
    let manifest = devforge_plugin_manifest::Manifest::parse(
        r#"schema = 1
[plugin]
id = "com.example.java"
name = "java.name"
version = "1.0.0"
[compatibility]
platform = ">=0.1.0"
"#,
    )
    .expect("manifest");
    let crate::file_templates::Contributed::One(template) = crate::file_templates::template_def(
        &manifest,
        &serde_json::json!({ "id": "class", "text": "t", "extension": "java", "body": "" }),
    )
    .expect("template") else {
        panic!("one template");
    };
    menus
        .registry()
        .add_action(crate::file_templates::action_of(&template).expect("action"));
    let mut keys = serde_json::Map::new();
    keys.insert("item.path".into(), serde_json::json!("/w/src"));
    menus
        .run_with(
            "project-1",
            "com.example.java.fileTemplate.class",
            serde_json::json!({ "item": { "path": "/w/src" } }),
            &keys,
        )
        .expect("runs with its template");
}

#[test]
fn a_plugin_s_own_unregistered_commands_go_to_its_ui_modules() {
    let shell = Arc::new(FakeShell::default());
    let (menus, _) = menus(&shell);
    let git = PluginId::parse("org.devlive.devforge.git").expect("git");
    let action = |id: &str, command: &str| devforge_core::ActionDef {
        id: id.into(),
        plugin: git.clone(),
        command: command.into(),
        text: "t".into(),
        role: None,
        when: None,
        keybinding: None,
        icon: None,
        placements: vec![devforge_core::Placement::parse("Editor.Popup.Vcs").expect("group")],
    };
    menus.registry().add_action(action(
        "git.history",
        "org.devlive.devforge.git.log.showHistory",
    ));
    menus
        .registry()
        .add_action(action("git.other", "org.devlive.devforge.maven.run"));
    let keys = serde_json::Map::new();
    assert_eq!(
        menus
            .run_with(
                "project-1",
                "git.history",
                serde_json::json!({ "path": "/w/A.java" }),
                &keys
            )
            .expect("handed to the page"),
        serde_json::Value::Null
    );
    // Someone else's command is not the plugin's to hand over.
    assert_eq!(
        menus
            .run_with("project-1", "git.other", serde_json::Value::Null, &keys)
            .expect_err("not its own")
            .code(),
        "command.not-found"
    );
}

#[test]
fn quits_from_the_application_menu_of_every_system() {
    let shell = Arc::new(FakeShell::default());
    let (menus, _) = menus(&shell);
    // macOS has it in the application menu, not in the window's File menu.
    menus
        .run_native("project-1", crate::menus::QUIT_ACTION)
        .expect("quit");
    assert!(shell.quit.load(std::sync::atomic::Ordering::SeqCst));
}
