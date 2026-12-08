use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;

use devforge_base::PluginId;
use devforge_core::{CommandRegistry, MenuNode, MenuRegistry};
use devforge_plugin_manager::{DisabledList, Origin, PluginDirs, PluginState};
use devforge_plugin_manifest::Manifest;
use serde_json::json;

use super::{Plugins, Targets, group_def, status_bar_widget, tool_window};
use crate::grammars::Grammars;
use crate::i18n::Translations;
use crate::plugin_files::PluginFiles;
use crate::settings::SettingsService;
use crate::views::Views;
use crate::workbench::{Alignment, Anchor, Workbench};

const MAVEN: &str = "org.devlive.devforge.maven";

fn id(text: &str) -> PluginId {
    PluginId::parse(text).expect("id")
}

fn maven_manifest(version: &str, platform: &str) -> String {
    format!(
        r#"schema = 1
[plugin]
id = "{MAVEN}"
name = "plugin.maven.name"
version = "{version}"
[compatibility]
platform = "{platform}"
[activation]
on = ["command:maven.*"]

[[actions]]
id = "maven.reload"
command = "maven.reload"
text = "action.maven.reload"
keybinding = "CmdOrCtrl+Shift+I"
groups = ["Maven.Menu"]

[[extensions."org.devlive.devforge.platform.actionGroup"]]
id = "Maven.Menu"
text = "menu.maven"
popup = true
groups = ["MainMenu"]

[[extensions."org.devlive.devforge.platform.toolWindow"]]
id = "projects"
anchor = "right"
title = "toolwindow.maven.title"
icon = "icons/maven.svg"

[[extensions."org.devlive.devforge.platform.statusBarWidget"]]
id = "status"
text = "status.maven"
alignment = "left"
"#
    )
}

fn write(dir: &Path, files: &[(&str, &str)]) {
    for (name, text) in files {
        let path = dir.join(name);
        fs::create_dir_all(path.parent().expect("parent")).expect("dir");
        fs::write(path, text).expect("write");
    }
}

fn maven_files(version: &str, platform: &str) -> Vec<(&'static str, String)> {
    vec![
        ("plugin.toml", maven_manifest(version, platform)),
        (
            "locales/en.json",
            r#"{"plugin.maven.name": "Maven", "action.maven.reload": "Reload Maven Projects", "menu.maven": "Maven", "toolwindow.maven.title": "Maven", "status.maven": "Maven ready"}"#.to_string(),
        ),
        ("locales/zh-CN.json", r#"{"menu.maven": "Maven 菜单"}"#.to_string()),
    ]
}

fn install(dirs: &PluginDirs, plugin: &str, files: &[(&str, String)]) {
    let dir = dirs.root().join(plugin);
    let files: Vec<(&str, &str)> = files.iter().map(|(n, t)| (*n, t.as_str())).collect();
    write(&dir, &files);
}

struct Fixture {
    _temp: tempfile::TempDir,
    user: PluginDirs,
    bundled: PluginDirs,
    translations: Arc<Translations>,
    menus: Arc<MenuRegistry>,
    workbench: Arc<Workbench>,
    plugins: Plugins,
}

fn fixture(system: &str) -> Fixture {
    let temp = tempfile::tempdir().expect("temp");
    let user = PluginDirs::new(temp.path().join("user"));
    let bundled = PluginDirs::new(temp.path().join("bundled"));
    let translations = Arc::new(Translations::new(vec![system.into()]).expect("translations"));
    let menus = Arc::new(MenuRegistry::new());
    let workbench = Arc::new(Workbench::new());
    let plugins = Plugins::new(Targets {
        translations: Arc::clone(&translations),
        menus: Arc::clone(&menus),
        workbench: Arc::clone(&workbench),
        grammars: Arc::new(Grammars::new()),
        themes: Arc::default(),
        views: Arc::new(Views::new()),
        files: Arc::new(PluginFiles::new()),
        settings: Arc::new(
            SettingsService::new(&PluginId::parse(crate::i18n::PLATFORM).expect("id"), None)
                .expect("settings"),
        ),
    });
    Fixture {
        _temp: temp,
        user,
        bundled,
        translations,
        menus,
        workbench,
        plugins,
    }
}

impl Fixture {
    fn load(&self, disabled: &DisabledList) -> Vec<String> {
        fs::create_dir_all(self.user.root()).expect("user root");
        self.plugins
            .load(
                &[
                    (self.user.clone(), Origin::User),
                    (self.bundled.clone(), Origin::Bundled),
                ],
                disabled,
            )
            .into_iter()
            .map(|e| e.code().to_string())
            .collect()
    }

    fn state(&self, plugin: &str) -> Option<PluginState> {
        self.plugins.registry().state(&id(plugin))
    }
}

#[test]
fn a_resolved_plugin_contributes_everything_it_declares() {
    let f = fixture("en-US");
    install(&f.bundled, MAVEN, &maven_files("1.0.0", ">=0.1.0"));
    assert!(f.load(&DisabledList::default()).is_empty());
    assert_eq!(f.state(MAVEN), Some(PluginState::Resolved));

    let state = f.workbench.state("project-1");
    assert_eq!(state.tool_windows.len(), 1);
    let window = &state.tool_windows[0];
    assert_eq!(window.id, format!("{MAVEN}.projects"));
    assert_eq!(window.anchor, Anchor::Right);
    assert_eq!(window.icon, None, "file icons wait for plugin resources");
    assert_eq!(state.status_bar_widgets[0].alignment, Alignment::Left);

    // The action shows in its group, disabled: no code implements the command yet.
    let commands = CommandRegistry::new();
    let menu = f.menus.resolve("MainMenu", &HashMap::new(), &commands);
    let MenuNode::Submenu { text, children, .. } = &menu[0] else {
        panic!("expected a submenu, got {menu:?}");
    };
    assert_eq!(text, "menu.maven");
    assert!(matches!(
        &children[0],
        MenuNode::Action { id, enabled: false, keybinding: Some(_), .. } if id == "maven.reload"
    ));

    let messages = f.translations.messages(&id(MAVEN));
    assert_eq!(
        messages.get("menu.maven").map(String::as_str),
        Some("Maven")
    );
}

#[test]
fn a_plugin_s_own_locale_files_translate_it() {
    let f = fixture("zh-CN");
    install(&f.bundled, MAVEN, &maven_files("1.0.0", ">=0.1.0"));
    install(
        &f.bundled,
        "org.devlive.devforge.lang-pack.zh-cn",
        &[
            (
                "plugin.toml",
                r#"schema = 1
[plugin]
id = "org.devlive.devforge.lang-pack.zh-cn"
kind = "language-pack"
name = "lang-pack.zh-cn.name"
version = "1.0.0"
[compatibility]
platform = ">=0.1.0"
[language-pack]
locale = "zh-CN"
native-name = "简体中文"
targets = [{ plugin = "org.devlive.devforge.platform", version = ">=0.1.0", file = "translations/platform.json" }]
"#
                .to_string(),
            ),
            ("translations/platform.json", r#"{"window": {"close": "关闭"}}"#.to_string()),
            (
                "locales/en.json",
                r#"{"lang-pack.zh-cn.name": "Simplified Chinese Language Pack"}"#.to_string(),
            ),
            (
                "locales/zh-CN.json",
                r#"{"lang-pack.zh-cn.name": "简体中文语言包"}"#.to_string(),
            ),
        ],
    );
    assert!(f.load(&DisabledList::default()).is_empty());
    assert_eq!(f.translations.state().locale, "zh-CN");
    let messages = f.translations.messages(&id(MAVEN));
    assert_eq!(
        messages.get("menu.maven").map(String::as_str),
        Some("Maven 菜单")
    );
    assert_eq!(
        messages.get("status.maven").map(String::as_str),
        Some("Maven ready"),
        "untranslated keys stay English"
    );
    // A language pack's own name is translated like any plugin's.
    let pack = f
        .translations
        .messages(&id("org.devlive.devforge.lang-pack.zh-cn"));
    assert_eq!(
        pack.get("lang-pack.zh-cn.name").map(String::as_str),
        Some("简体中文语言包")
    );
}

#[test]
fn the_user_s_copy_wins_and_disabled_or_unresolved_plugins_stay_out() {
    let f = fixture("en-US");
    install(&f.bundled, MAVEN, &maven_files("1.0.0", ">=0.1.0"));
    install(&f.user, MAVEN, &maven_files("2.0.0", ">=0.1.0"));
    let gradle = "org.devlive.devforge.gradle";
    install(
        &f.user,
        gradle,
        &[(
            "plugin.toml",
            maven_manifest("1.0.0", ">=0.1.0")
                .replace(MAVEN, gradle)
                .replace("maven.", "gradle."),
        )],
    );
    let future = "org.devlive.devforge.future";
    install(
        &f.user,
        future,
        &[(
            "plugin.toml",
            maven_manifest("1.0.0", ">=99.0.0")
                .replace(MAVEN, future)
                .replace("maven.", "future."),
        )],
    );
    let list = f.user.disabled_list();
    fs::create_dir_all(list.parent().expect("parent")).expect("dir");
    fs::write(&list, format!("{gradle}\n")).expect("disabled");
    let disabled = DisabledList::load(list).expect("load");

    assert!(f.load(&disabled).is_empty());
    let maven = f.plugins.registry().get(&id(MAVEN)).expect("maven");
    assert_eq!(maven.manifest.plugin.version.to_string(), "2.0.0");
    assert_eq!(maven.origin, Origin::User);
    assert_eq!(f.state(gradle), Some(PluginState::Disabled));
    assert_eq!(f.state(future), Some(PluginState::ResolveFailed));

    let windows: Vec<String> = f
        .workbench
        .state("w")
        .tool_windows
        .into_iter()
        .map(|w| w.id)
        .collect();
    assert_eq!(windows, [format!("{MAVEN}.projects")]);
    let listed: Vec<(String, PluginState)> = f
        .plugins
        .list("")
        .into_iter()
        .map(|p| (p.id.to_string(), p.state))
        .collect();
    assert_eq!(listed.len(), 3);
}

#[test]
fn withdrawing_takes_every_contribution_back() {
    let f = fixture("en-US");
    install(&f.bundled, MAVEN, &maven_files("1.0.0", ">=0.1.0"));
    f.load(&DisabledList::default());
    f.plugins.withdraw(&id(MAVEN));
    assert!(f.workbench.state("w").tool_windows.is_empty());
    assert!(f.workbench.state("w").status_bar_widgets.is_empty());
    assert!(
        f.menus
            .resolve("MainMenu", &HashMap::new(), &CommandRegistry::new())
            .is_empty()
    );
    assert!(f.translations.messages(&id(MAVEN)).is_empty());
}

#[test]
fn broken_contributions_are_reported() {
    let plugin = id(MAVEN);
    let missing_text =
        group_def(&plugin, &json!({"id": "G", "popup": true})).expect_err("popup without text");
    assert_eq!(missing_text.code(), "plugin.contribution.invalid");
    let bad_placement = group_def(&plugin, &json!({"id": "G", "groups": ["Main@sideways:x"]}))
        .expect_err("placement");
    assert_eq!(bad_placement.code(), "plugin.contribution.invalid");
    let nowhere = Path::new("/nowhere");
    let manifest = Manifest::parse(&maven_manifest("1.0.0", ">=0.1.0")).expect("manifest");
    assert_eq!(
        tool_window(&manifest, nowhere, &json!({"id": "x"}))
            .expect_err("no title")
            .code(),
        "plugin.contribution.invalid"
    );
    assert_eq!(
        tool_window(
            &manifest,
            nowhere,
            &json!({"id": "x", "title": "t", "view": "../v.toml"})
        )
        .expect_err("outside")
        .code(),
        "plugin.contribution.invalid"
    );
    let widget = status_bar_widget(&plugin, &json!({"id": "w", "text": "t"})).expect("widget");
    assert_eq!(widget.alignment, Alignment::Right);
    let (window, view) = tool_window(
        &manifest,
        nowhere,
        &json!({"id": "x", "title": "t", "icon": "terminal"}),
    )
    .expect("window");
    assert_eq!(window.icon.as_deref(), Some("terminal"));
    assert!(view.is_none() && !window.has_view);
}

/// The official grammar plugin shipped with the application.
#[test]
fn the_bundled_grammar_plugin_registers_its_grammars() {
    let f = fixture("en-US");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../plugins/textmate");
    let target = f.bundled.root().join("org.devlive.devforge.textmate");
    fs::create_dir_all(target.join("grammars")).expect("dir");
    fs::create_dir_all(target.join("locales")).expect("dir");
    for file in ["plugin.toml", "locales/en.json"] {
        fs::copy(source.join(file), target.join(file)).expect("copy");
    }
    for entry in fs::read_dir(source.join("grammars"))
        .expect("grammars")
        .flatten()
    {
        fs::copy(
            entry.path(),
            target.join("grammars").join(entry.file_name()),
        )
        .expect("copy");
    }
    assert!(f.load(&DisabledList::default()).is_empty());
    let grammars = f.plugins.targets.grammars.clone();
    for (file, scope) in [
        ("Main.java", "source.java"),
        ("pom.xml", "text.xml"),
        ("package.json", "source.json"),
        ("application.yml", "source.yaml"),
        ("application.properties", "source.properties"),
    ] {
        let info = grammars.for_path(Path::new(file)).expect(file);
        assert_eq!(info.scope_name, scope);
        let text = grammars.content(scope).expect("content");
        let parsed: serde_json::Value = serde_json::from_str(&text).expect("valid JSON");
        assert_eq!(parsed["scopeName"], scope);
    }
}

#[test]
fn a_tool_window_with_a_view_serves_it() {
    let f = fixture("en-US");
    let mut files = maven_files("1.0.0", ">=0.1.0");
    files[0].1 = files[0].1.replace(
        "icon = \"icons/maven.svg\"",
        "icon = \"icons/maven.svg\"\nview = \"ui/views/projects.json\"",
    );
    files.push((
        "ui/views/projects.json",
        r#"{"type": "list", "id": "goals", "source": {"items": [{"name": "clean"}, {"name": "install"}]}, "item": {"text": "name"}}"#.to_string(),
    ));
    install(&f.bundled, MAVEN, &files);
    assert!(f.load(&DisabledList::default()).is_empty());
    let window_id = format!("{MAVEN}.projects");
    let window = f
        .workbench
        .state("w")
        .tool_windows
        .into_iter()
        .find(|w| w.id == window_id)
        .expect("window");
    assert!(window.has_view);
    let page = f
        .plugins
        .targets
        .views
        .data("w", &window_id, "goals", None, "inst", 0, 10)
        .expect("data");
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0]["name"], "install");
}

#[test]
fn a_ui_module_needs_its_permission_and_is_served() {
    let f = fixture("en-US");
    let mut files = maven_files("1.0.0", ">=0.1.0");
    files[0].1 = files[0].1.replace(
        "icon = \"icons/maven.svg\"",
        "icon = \"icons/maven.svg\"\nmodule = \"ui/module/index.js\"",
    );
    files.push((
        "ui/module/index.js",
        "export default () => () => null;".to_string(),
    ));
    install(&f.bundled, MAVEN, &files);
    // Without the permission the tool window is refused.
    assert_eq!(
        f.load(&DisabledList::default()),
        ["plugin.ui-module.not-permitted"]
    );

    let g = fixture("en-US");
    files[0].1 = files[0].1.replace(
        "[activation]",
        "[permissions]\nui = [\"toolwindow\", \"ui-module\"]\n[activation]",
    );
    install(&g.bundled, MAVEN, &files);
    assert!(g.load(&DisabledList::default()).is_empty());
    let window = g
        .workbench
        .state("w")
        .tool_windows
        .into_iter()
        .next()
        .expect("window");
    assert_eq!(window.module.as_deref(), Some("ui/module/index.js"));
    assert_eq!(window.version, "1.0.0");
    let served = g
        .plugins
        .targets
        .files
        .resolve(&format!("{MAVEN}/ui/module/index.js"))
        .expect("served");
    assert_eq!(served.mime, "text/javascript");

    let manifest = Manifest::parse(&files[0].1).expect("manifest");
    let both = tool_window(
        &manifest,
        Path::new("/nowhere"),
        &json!({"id": "x", "title": "t", "view": "ui/v.json", "module": "ui/m.js"}),
    )
    .expect_err("both");
    assert_eq!(both.code(), "plugin.contribution.invalid");
    let outside = tool_window(
        &manifest,
        Path::new("/nowhere"),
        &json!({"id": "x", "title": "t", "module": "bin/m.js"}),
    )
    .expect_err("outside ui");
    assert_eq!(outside.code(), "plugin.contribution.invalid");
}

/// The UI module sample (plugins/samples/module-demo) loads and serves its module.
#[test]
fn the_module_sample_loads() {
    let f = fixture("en-US");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../plugins/samples/module-demo");
    let id = "org.devlive.devforge.sample.module-demo";
    let target = f.bundled.root().join(id);
    for file in ["plugin.toml", "locales/en.json", "ui/module/index.js"] {
        fs::create_dir_all(target.join(file).parent().expect("parent")).expect("dir");
        fs::copy(source.join(file), target.join(file)).expect("copy");
    }
    assert!(f.load(&DisabledList::default()).is_empty());
    let window = f
        .workbench
        .state("w")
        .tool_windows
        .into_iter()
        .next()
        .expect("window");
    assert_eq!(window.module.as_deref(), Some("ui/module/index.js"));
    assert!(
        f.plugins
            .targets
            .files
            .resolve(&format!("{id}/ui/module/index.js"))
            .is_ok()
    );
}

#[test]
fn a_webview_needs_its_permission_and_one_kind_of_content() {
    let base = maven_manifest("1.0.0", ">=0.1.0");
    let manifest = Manifest::parse(&base).expect("manifest");
    let page = json!({"id": "x", "title": "t", "webview": "ui/page/index.html"});
    assert_eq!(
        tool_window(&manifest, Path::new("/p"), &page)
            .expect_err("no permission")
            .code(),
        "plugin.webview.not-permitted"
    );
    let allowed = Manifest::parse(&base.replace(
        "[activation]",
        "[permissions]\nui = [\"webview\"]\n[activation]",
    ))
    .expect("manifest");
    let (window, _) = tool_window(&allowed, Path::new("/p"), &page).expect("window");
    assert_eq!(window.webview.as_deref(), Some("ui/page/index.html"));
    let both = json!({"id": "x", "title": "t", "webview": "ui/a.html", "module": "ui/m.js"});
    assert_eq!(
        tool_window(&allowed, Path::new("/p"), &both)
            .expect_err("both")
            .code(),
        "plugin.contribution.invalid"
    );
}

/// The sandboxed page sample (plugins/samples/webview-demo) loads and its page is served with
/// a policy.
#[test]
fn the_webview_sample_loads() {
    let f = fixture("en-US");
    let source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../plugins/samples/webview-demo");
    let id = "org.devlive.devforge.sample.webview-demo";
    let target = f.bundled.root().join(id);
    for file in [
        "plugin.toml",
        "locales/en.json",
        "ui/page/index.html",
        "ui/page/app.js",
        "ui/page/style.css",
    ] {
        fs::create_dir_all(target.join(file).parent().expect("parent")).expect("dir");
        fs::copy(source.join(file), target.join(file)).expect("copy");
    }
    assert!(f.load(&DisabledList::default()).is_empty());
    let window = f
        .workbench
        .state("w")
        .tool_windows
        .into_iter()
        .next()
        .expect("window");
    assert_eq!(window.webview.as_deref(), Some("ui/page/index.html"));
    let page = f
        .plugins
        .targets
        .files
        .resolve(&format!("{id}/ui/page/index.html"))
        .expect("page");
    assert!(page.policy.is_some());
}

/// The bundled project view (plugins/project-view) shows the window's project files, which its
/// own process lists.
#[test]
fn the_project_view_lists_the_project() {
    let f = fixture("en-US");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../plugins/project-view");
    let id = "org.devlive.devforge.project-view";
    let target = f.bundled.root().join(id);
    for file in ["plugin.toml", "locales/en.json", "ui/views/project.toml"] {
        fs::create_dir_all(target.join(file).parent().expect("parent")).expect("dir");
        fs::copy(source.join(file), target.join(file)).expect("copy");
    }
    assert!(f.load(&DisabledList::default()).is_empty());
    let window = f
        .workbench
        .state("project-1")
        .tool_windows
        .into_iter()
        .next()
        .expect("window");
    assert_eq!(window.id, format!("{id}.project"));
    assert!(window.has_view);
    assert_eq!(
        f.workbench.state("project-1").layout.left.open.as_deref(),
        Some(window.id.as_str()),
        "the project view opens by default"
    );

    // The file tree comes from the plugin's own process, built into its package.
    let manifest = Manifest::parse(&fs::read_to_string(target.join("plugin.toml")).expect("read"))
        .expect("manifest");
    assert_eq!(
        manifest.plugin.entry.as_deref(),
        Some("bin/{target}/devforge-project-view{exe}")
    );
    let view = f.plugins.targets.views.get(&window.id).expect("view");
    assert!(crate::views::uses_provider(&view.root, "files"));
}

/// The bundled terminal (plugins/terminal) brings its own panel and its own process.
#[test]
fn the_terminal_plugin_brings_its_own_panel() {
    let f = fixture("en-US");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../plugins/terminal");
    let id = "org.devlive.devforge.terminal";
    let target = f.bundled.root().join(id);
    for file in [
        "plugin.toml",
        "locales/en.json",
        "ui/terminal.js",
        "ui/theme.js",
        "ui/vendor/xterm.mjs",
        "ui/vendor/addon-fit.mjs",
        "ui/vendor/xterm.css",
    ] {
        fs::create_dir_all(target.join(file).parent().expect("parent")).expect("dir");
        fs::copy(source.join(file), target.join(file)).expect("copy");
    }
    assert!(f.load(&DisabledList::default()).is_empty());
    let window = f
        .workbench
        .state("project-1")
        .tool_windows
        .into_iter()
        .next()
        .expect("window");
    assert_eq!(window.id, format!("{id}.terminal"));
    assert_eq!(window.anchor, crate::workbench::Anchor::Bottom);
    assert_eq!(window.module.as_deref(), Some("ui/terminal.js"));
    assert!(!window.has_view);
    // Everything the panel loads is served from the plugin's own package.
    for file in [
        "ui/terminal.js",
        "ui/vendor/xterm.mjs",
        "ui/vendor/xterm.css",
    ] {
        f.plugins
            .targets
            .files
            .resolve(&format!("{id}/{file}"))
            .expect(file);
    }
    // Its code is a process of its own, built into the package.
    let manifest = Manifest::parse(&fs::read_to_string(target.join("plugin.toml")).expect("read"))
        .expect("manifest");
    assert_eq!(
        manifest.plugin.entry.as_deref(),
        Some("bin/{target}/devforge-terminal{exe}")
    );
}

#[test]
fn a_plugin_s_settings_get_a_page() {
    let f = fixture("en-US");
    let mut files = maven_files("1.0.0", ">=0.1.0");
    files[0].1 = files[0].1.replace(
        "[activation]",
        "[settings]\nschema = \"settings.schema.json\"\npage = { parent = \"build-tools\", title = \"settings.maven\" }\n[activation]",
    );
    files.push((
        "settings.schema.json",
        r#"{"type": "object", "properties": {"offline": {"type": "boolean", "default": false, "title": "settings.offline"}}}"#.to_string(),
    ));
    install(&f.bundled, MAVEN, &files);
    assert!(f.load(&DisabledList::default()).is_empty());
    let settings = &f.plugins.targets.settings;
    let page = settings.page("maven").expect("page");
    assert_eq!(page.info.title, "settings.maven");
    assert_eq!(page.info.parent.as_deref(), Some("build-tools"));
    assert_eq!(page.properties[0].key, "maven.offline");
    f.plugins.withdraw(&id(MAVEN));
    assert_eq!(
        settings.page("maven").expect_err("gone").code(),
        "settings.page.unknown"
    );
}

/// A `.dfp` package of the maven fixture at `version`, written next to the plugin folders.
fn package(f: &Fixture, version: &str, extra_permission: bool) -> std::path::PathBuf {
    let mut builder = devforge_plugin_manager::PackageBuilder::new();
    for (path, text) in maven_files(version, ">=0.1.0") {
        let text = if path == "plugin.toml" && extra_permission {
            text.replace(
                "[activation]",
                "[permissions]\nui = [\"toolwindow\"]\n[activation]",
            )
        } else {
            text
        };
        builder.file(path, text.into_bytes()).expect("file");
    }
    builder
        .file(
            "icons/maven.svg",
            b"<svg xmlns='http://www.w3.org/2000/svg'/>".to_vec(),
        )
        .expect("icon");
    let file = f
        .user
        .root()
        .parent()
        .expect("root")
        .join(format!("maven-{version}.dfp"));
    fs::create_dir_all(file.parent().expect("parent")).expect("dir");
    builder
        .write(fs::File::create(&file).expect("create"))
        .expect("write");
    file
}

fn tool_windows(f: &Fixture) -> Vec<String> {
    f.workbench
        .state("w")
        .tool_windows
        .into_iter()
        .map(|w| w.id)
        .collect()
}

#[test]
fn installs_updates_rolls_back_and_uninstalls_packages() {
    let f = fixture("en-US");
    assert!(f.load(&DisabledList::default()).is_empty());
    assert!(tool_windows(&f).is_empty());

    // Install: checked and staged first, installed once confirmed.
    let first = f
        .plugins
        .inspect(&package(&f, "1.0.0", false))
        .expect("inspect");
    assert_eq!(first.id.as_str(), MAVEN);
    assert_eq!(first.installed, None);
    assert_eq!(first.trust, "unsigned");
    let report = f.plugins.install(&first.token).expect("install");
    assert!(report.applied);
    assert_eq!(tool_windows(&f), [format!("{MAVEN}.projects")]);
    assert!(f.user.live(&id(MAVEN)).join("plugin.toml").is_file());

    // Update: the new permission is pointed out; the old version is kept.
    let second = f
        .plugins
        .inspect(&package(&f, "2.0.0", true))
        .expect("inspect update");
    assert_eq!(second.installed.as_deref(), Some("1.0.0"));
    assert_eq!(second.added_permissions, ["ui: toolwindow"]);
    assert!(f.plugins.install(&second.token).expect("update").applied);
    let listed = f.plugins.list("maven");
    assert_eq!(listed[0].version, "2.0.0");
    assert_eq!(listed[0].rollback.as_deref(), Some("1.0.0"));
    assert!(listed[0].removable);
    assert_eq!(
        tool_windows(&f),
        [format!("{MAVEN}.projects")],
        "contributed once, not twice"
    );

    // Roll back to 1.0.0, which keeps 2.0.0 in turn.
    assert!(f.plugins.rollback(&id(MAVEN)).expect("rollback").applied);
    let listed = f.plugins.list("");
    assert_eq!(listed[0].version, "1.0.0");
    assert_eq!(listed[0].rollback.as_deref(), Some("2.0.0"));

    // A discarded package leaves nothing staged.
    let third = f
        .plugins
        .inspect(&package(&f, "3.0.0", false))
        .expect("inspect");
    f.plugins.discard(&third.token).expect("discard");
    assert_eq!(
        f.plugins.install(&third.token).expect_err("gone").code(),
        "plugin.package.unknown"
    );

    // Uninstall removes contributions and files.
    assert!(f.plugins.uninstall(&id(MAVEN)).expect("uninstall").applied);
    assert!(tool_windows(&f).is_empty());
    assert!(!f.user.live(&id(MAVEN)).exists());
    assert!(f.plugins.list("").is_empty());
}

#[test]
fn disabling_withdraws_and_enabling_restores_contributions() {
    let f = fixture("en-US");
    install(&f.bundled, MAVEN, &maven_files("1.0.0", ">=0.1.0"));
    fs::create_dir_all(f.user.root()).expect("user root");
    let list_file = f.user.disabled_list();
    let disabled = DisabledList::load(list_file.clone()).expect("list");
    assert!(f.load(&disabled).is_empty());
    assert_eq!(tool_windows(&f).len(), 1);

    let impact = f.plugins.disable_impact(&id(MAVEN)).expect("impact");
    assert!(impact.required_by.is_empty());
    assert!(
        f.plugins
            .set_enabled(&id(MAVEN), false)
            .expect("disable")
            .applied
    );
    assert!(tool_windows(&f).is_empty());
    assert_eq!(f.plugins.list("")[0].state, PluginState::Disabled);
    assert!(
        fs::read_to_string(&list_file)
            .expect("saved")
            .contains(MAVEN),
        "the choice survives a restart"
    );

    assert!(
        f.plugins
            .set_enabled(&id(MAVEN), true)
            .expect("enable")
            .applied
    );
    assert_eq!(tool_windows(&f).len(), 1);

    // Shipped plugins stay: they can be disabled, not removed.
    assert_eq!(
        f.plugins.uninstall(&id(MAVEN)).expect_err("bundled").code(),
        "plugin.uninstall.bundled"
    );
    assert!(!f.plugins.list("")[0].removable);
}

/// The bundled high contrast themes (plugins/theme-high-contrast) give the tokens new colors.
#[test]
fn the_high_contrast_plugin_contributes_its_themes() {
    let f = fixture("en-US");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../plugins/theme-high-contrast");
    let id = "org.devlive.devforge.theme-high-contrast";
    let target = f.bundled.root().join(id);
    for file in [
        "plugin.toml",
        "locales/en.json",
        "themes/high-contrast-dark.json",
        "themes/high-contrast-light.json",
    ] {
        fs::create_dir_all(target.join(file).parent().expect("parent")).expect("dir");
        fs::copy(source.join(file), target.join(file)).expect("copy");
    }
    assert!(f.load(&DisabledList::default()).is_empty());
    let themes = &f.plugins.targets.themes;
    let ids: Vec<String> = themes.list().into_iter().map(|theme| theme.id).collect();
    assert_eq!(ids, [format!("{id}.dark"), format!("{id}.light")]);
    let dark = themes.colors(&format!("{id}.dark")).expect("dark");
    assert_eq!(dark.base, crate::themes::Base::Dark);
    assert_eq!(dark.colors["bg"], "#000000");

    // Taking the plugin's contributions back takes its themes away.
    f.plugins.withdraw(&PluginId::parse(id).expect("id"));
    assert!(themes.list().is_empty());
}

#[test]
fn a_theme_with_a_bad_color_is_refused() {
    let f = fixture("en-US");
    let dir = f.bundled.root().join("org.example.bad-theme");
    fs::create_dir_all(dir.join("themes")).expect("dir");
    fs::write(
        dir.join("plugin.toml"),
        "schema = 1\n[plugin]\nid = \"org.example.bad-theme\"\nname = \"n\"\nversion = \"1.0.0\"\n[compatibility]\nplatform = \">=0.1.0\"\n[[extensions.\"org.devlive.devforge.platform.theme\"]]\nid = \"x\"\nlabel = \"x\"\nbase = \"dark\"\nfile = \"themes/x.json\"\n",
    )
    .expect("manifest");
    fs::write(
        dir.join("themes/x.json"),
        r#"{"colors": {"bg": "red; color: blue"}}"#,
    )
    .expect("theme");
    let problems = f.load(&DisabledList::default());
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(f.plugins.targets.themes.list().is_empty());
}
