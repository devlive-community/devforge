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
            "File[Open… - Settings… Plugins…{quit}] Edit[Undo Redo - Cut Copy Paste - Select All] Navigate[Search Everywhere…] Window[Minimize Zoom]"
        )
    );
    assert_eq!(
        shape(&menus.main_menu("project-1")),
        format!(
            "File[Open… Open File… - Save All - Settings… Plugins… - Close Tab Close Project{quit}] Edit[Undo Redo - Cut Copy Paste - Select All - Find in Files…] Navigate[Search Everywhere…] Window[Minimize Zoom - Split Right Split Down]"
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
