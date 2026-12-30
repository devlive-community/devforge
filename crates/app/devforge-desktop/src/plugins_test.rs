use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::Path;
use std::sync::Arc;

use devforge_base::PluginId;
use devforge_core::{CommandRegistry, MenuNode, MenuRegistry};
use devforge_plugin_manager::{DisabledList, Origin, PluginDirs, PluginState};
use devforge_plugin_manifest::Manifest;
use serde_json::json;

use super::{Plugins, Targets, group_def, packs, status_bar_widget, tool_window};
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

pub(crate) struct Fixture {
    pub(crate) _temp: tempfile::TempDir,
    pub(crate) user: PluginDirs,
    bundled: PluginDirs,
    translations: Arc<Translations>,
    menus: Arc<MenuRegistry>,
    workbench: Arc<Workbench>,
    pub(crate) plugins: Arc<Plugins>,
}

pub(crate) fn fixture(system: &str) -> Fixture {
    let temp = tempfile::tempdir().expect("temp");
    let user = PluginDirs::new(temp.path().join("user"));
    let bundled = PluginDirs::new(temp.path().join("bundled"));
    let translations = Arc::new(Translations::new(vec![system.into()]).expect("translations"));
    let menus = Arc::new(MenuRegistry::new());
    let workbench = Arc::new(Workbench::new());
    let plugins = Arc::new(Plugins::new(Targets {
        translations: Arc::clone(&translations),
        menus: Arc::clone(&menus),
        workbench: Arc::clone(&workbench),
        grammars: Arc::new(Grammars::new()),
        themes: Arc::default(),
        icon_themes: Arc::default(),
        views: Arc::new(Views::new()),
        files: Arc::new(PluginFiles::new()),
        structures: Arc::default(),
        formatters: Arc::default(),
        file_styles: Arc::default(),
        file_checkers: crate::testing::file_checkers(),
        inline_completions: Default::default(),
        annotators: Arc::default(),
        editor_keys: Arc::default(),
        file_editors: Arc::default(),
        code_blocks: Arc::default(),
        file_operations: Arc::default(),
        key_schemes: Arc::default(),
        change_trackers: Arc::default(),
        accounts: Arc::default(),
        markers: Arc::default(),
        console_filters: Arc::default(),
        new_projects: crate::testing::new_projects(),
        generators: Arc::default(),
        templates: Arc::default(),
        workspaces: Arc::default(),
        run_types: Arc::default(),
        languages: Arc::default(),
        indexes: Arc::default(),
        symbols: Arc::default(),
        file_systems: Arc::default(),
        file_templates: Arc::default(),
        onboarding_steps: Arc::default(),
        ai: crate::testing::ai(),
        ai_context: Default::default(),
        ai_approvals: Default::default(),
        ai_background: Default::default(),
        ai_tools: Default::default(),
        file_decorations: Arc::new(crate::file_decorations::FileDecorations::new(Arc::default())),
        settings: Arc::new(
            SettingsService::new(&PluginId::parse(crate::i18n::PLATFORM).expect("id"), None)
                .expect("settings"),
        ),
    }));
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
    pub(crate) fn load(&self, disabled: &DisabledList) -> Vec<String> {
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
fn a_plugin_without_its_license_is_listed_with_the_whole_error() {
    let f = fixture("en-US");
    let manifest = maven_manifest("1.0.0", ">=0.1.0").replacen(
        "[plugin]\n",
        "[plugin]\nedition = \"ultimate\"\n",
        1,
    );
    install(&f.bundled, MAVEN, &[("plugin.toml", manifest)]);
    f.load(&DisabledList::default());
    let listed = f.plugins.list("");
    let problem = listed[0].problem.as_ref().expect("a problem");
    assert_eq!(problem.code(), "plugin.entitlement.missing");
    assert_eq!(problem.param("plugin"), Some(&MAVEN.into()));
}

#[test]
fn a_disabled_plugin_is_listed_by_its_translated_name() {
    let f = fixture("en-US");
    let mut files = maven_files("1.0.0", ">=0.1.0");
    files[1].1 = r#"{"plugin.maven.name": "Maven Build"}"#.to_string();
    install(&f.bundled, MAVEN, &files);
    let list = f.user.disabled_list();
    fs::create_dir_all(list.parent().expect("parent")).expect("dir");
    fs::write(&list, format!("{MAVEN}\n")).expect("disabled");
    let disabled = DisabledList::load(list).expect("load");
    assert!(f.load(&disabled).is_empty());
    assert_eq!(f.state(MAVEN), Some(PluginState::Disabled));

    let listed = f.plugins.list("");
    assert_eq!(listed[0].name, "plugin.maven.name");
    assert_eq!(listed[0].label, "Maven Build", "never the bare key");
    assert_eq!(
        f.plugins.list("build").len(),
        1,
        "the search matches the name"
    );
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
    let widget = status_bar_widget(&manifest, &json!({"id": "w", "text": "t"})).expect("widget");
    assert_eq!(widget.alignment, Alignment::Right);
    assert_eq!(widget.module, None);
    let drawn = json!({"id": "w", "text": "t", "module": "ui/widget.js"});
    let permitted = Manifest::parse(&format!(
        "{}\n[permissions]\nui = [\"ui-module\"]\n",
        maven_manifest("1.0.0", ">=0.1.0")
    ))
    .expect("manifest");
    if manifest.permissions.ui.is_empty() {
        assert_eq!(
            status_bar_widget(&manifest, &drawn)
                .expect_err("no permission")
                .code(),
            "plugin.ui-module.not-permitted"
        );
    }
    let widget = status_bar_widget(&permitted, &drawn).expect("widget");
    assert_eq!(widget.module.as_deref(), Some("ui/widget.js"));
    assert_eq!(widget.version, "1.0.0");
    assert_eq!(
        status_bar_widget(
            &permitted,
            &json!({"id": "w", "text": "t", "module": "w.js"})
        )
        .expect_err("outside ui")
        .code(),
        "plugin.contribution.invalid"
    );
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
fn a_settings_page_drawn_by_a_ui_module_needs_its_permission() {
    let f = fixture("en-US");
    let mut files = maven_files("1.0.0", ">=0.1.0");
    files[0].1.push_str(
        "\n[[extensions.\"org.devlive.devforge.platform.settingsPage\"]]\nid = \"maven-homes\"\ntitle = \"page.homes\"\nmodule = \"ui/homes.js\"\n",
    );
    files.push((
        "ui/homes.js",
        "export default () => () => null;".to_string(),
    ));
    install(&f.bundled, MAVEN, &files);
    assert_eq!(
        f.load(&DisabledList::default()),
        ["plugin.ui-module.not-permitted"]
    );

    let g = fixture("en-US");
    files[0].1 = files[0].1.replace(
        "[activation]",
        "[permissions]\nui = [\"ui-module\"]\n[activation]",
    );
    install(&g.bundled, MAVEN, &files);
    assert!(g.load(&DisabledList::default()).is_empty());
    let page = g
        .plugins
        .targets
        .settings
        .pages()
        .into_iter()
        .find(|page| page.id == "maven-homes")
        .expect("page");
    let module = page.module.expect("module");
    assert_eq!(module.path, "ui/homes.js");
    assert_eq!(module.version, "1.0.0");
    assert!(
        g.plugins
            .targets
            .settings
            .page("maven-homes")
            .expect("content")
            .properties
            .is_empty()
    );
    g.plugins.withdraw(&PluginId::parse(MAVEN).expect("id"));
    assert!(
        g.plugins
            .targets
            .settings
            .pages()
            .iter()
            .all(|page| page.id != "maven-homes")
    );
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
    let report = f
        .plugins
        .install(&first.token, &BTreeSet::new())
        .expect("install");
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
    assert!(
        f.plugins
            .install(&second.token, &BTreeSet::new())
            .expect("update")
            .applied
    );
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
        f.plugins
            .install(&third.token, &BTreeSet::new())
            .expect_err("gone")
            .code(),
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

/// The bundled theme pack (plugins/theme-pack) loads, and each of its themes colors every token
/// the high contrast ones do: interface, syntax and terminal.
#[test]
fn the_theme_pack_colors_every_token() {
    let f = fixture("en-US");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../plugins");
    let id = "org.devlive.devforge.theme-pack";
    let target = f.bundled.root().join(id);
    let names = ["ember", "tide", "paper", "meadow"];
    let mut files = vec!["plugin.toml".to_string(), "locales/en.json".to_string()];
    files.extend(names.iter().map(|name| format!("themes/{name}.json")));
    for file in &files {
        fs::create_dir_all(target.join(file).parent().expect("parent")).expect("dir");
        fs::copy(root.join("theme-pack").join(file), target.join(file)).expect("copy");
    }
    assert!(f.load(&DisabledList::default()).is_empty());
    let reference: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(root.join("theme-high-contrast/themes/high-contrast-dark.json"))
            .expect("reference"),
    )
    .expect("json");
    let tokens: Vec<&String> = reference["colors"]
        .as_object()
        .expect("colors")
        .keys()
        .collect();
    let themes = &f.plugins.targets.themes;
    for name in names {
        let theme = themes.colors(&format!("{id}.{name}")).expect("theme");
        for token in &tokens {
            assert!(
                theme.colors.contains_key(token.as_str()),
                "{name} leaves out {token}"
            );
        }
    }
}

/// An older copy the user has does not hide the newer one that came with the application.
#[test]
fn the_newest_copy_of_a_plugin_is_used() {
    for (own, shipped, used) in [
        ("1.0.0", "1.1.0", Origin::Bundled),
        ("1.1.0", "1.0.0", Origin::User),
        ("1.0.0", "1.0.0", Origin::User),
    ] {
        let f = fixture("en-US");
        install(&f.user, MAVEN, &maven_files(own, ">=0.1.0"));
        install(&f.bundled, MAVEN, &maven_files(shipped, ">=0.1.0"));
        assert!(f.load(&DisabledList::default()).is_empty());
        let record = f.plugins.registry.get(&PluginId::parse(MAVEN).expect("id"));
        assert_eq!(record.expect("plugin").origin, used, "{own} and {shipped}");
    }
}

/// The sample language (plugins/samples/language-demo) has only a manifest, and can be run.
#[test]
fn a_language_runs_by_rules_alone() {
    let f = fixture("en-US");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../plugins/samples/language-demo");
    let target = f
        .bundled
        .root()
        .join("org.devlive.devforge.sample.language-demo");
    let files = ["plugin.toml", "locales/en.json"];
    let files = files.map(|name| (name, fs::read_to_string(root.join(name)).expect("sample")));
    write(&target, &files.each_ref().map(|(n, t)| (*n, t.as_str())));
    let problems = f.load(&DisabledList::default());
    assert!(problems.is_empty(), "{problems:?}");
    let types = f
        .plugins
        .targets
        .run_types
        .producers_for(Path::new("/p/a.toy"));
    let kinds: Vec<(bool, bool)> = types.iter().map(|t| (t.tests, t.folders)).collect();
    assert_eq!(kinds, [(true, true), (false, false)]);
}

/// The bundled icons (plugins/file-icons) load: every icon named is there and used.
#[test]
fn the_file_icons_are_all_there() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../plugins/file-icons");
    let icons = crate::icon_themes::read(&root.join("icons.json")).expect("icons");
    let drawn = fs::read_dir(root.join("icons")).expect("folder").count();
    assert_eq!(icons.pictures.len(), drawn);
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

/// Writes a package of `files` to `file`.
fn package_of(file: &Path, files: &[(&str, String)]) -> std::path::PathBuf {
    let mut builder = devforge_plugin_manager::PackageBuilder::new();
    for (path, text) in files {
        builder.file(path, text.clone().into_bytes()).expect("file");
    }
    fs::create_dir_all(file.parent().expect("parent")).expect("dir");
    builder
        .write(fs::File::create(file).expect("create"))
        .expect("write");
    file.to_path_buf()
}

fn simple_plugin(plugin: &str, name: &str) -> Vec<(&'static str, String)> {
    vec![
        (
            "plugin.toml",
            format!(
                "schema = 1\n[plugin]\nid = \"{plugin}\"\nname = \"plugin.name\"\nversion = \"1.0.0\"\n[compatibility]\nplatform = \">=0.1.0\"\n"
            ),
        ),
        ("locales/en.json", format!(r#"{{"plugin.name": "{name}"}}"#)),
    ]
}

pub(crate) const WEB_PACK: &str = "org.example.pack.web";
const HTML: &str = "org.example.html";
const CSS: &str = "org.example.css";

fn web_pack(members: &str) -> Vec<(&'static str, String)> {
    vec![
        (
            "plugin.toml",
            format!(
                "schema = 1\n[plugin]\nid = \"{WEB_PACK}\"\nname = \"pack.web.name\"\nversion = \"1.0.0\"\nkind = \"pack\"\n[compatibility]\nplatform = \">=0.1.0\"\n[pack]\nmembers = [{members}]\n"
            ),
        ),
        (
            "locales/en.json",
            r#"{"pack.web.name": "Web Pack", "pack.web.description": "HTML and CSS"}"#.to_string(),
        ),
        (
            "locales/zh-CN.json",
            r#"{"pack.web.name": "Web 开发包"}"#.to_string(),
        ),
    ]
}

/// A catalog with the web pack (`members`) and the HTML and CSS plugins.
pub(crate) fn catalog(f: &Fixture, members: &str) -> std::path::PathBuf {
    let folder = f.user.root().parent().expect("root").join("catalog");
    package_of(&folder.join("web.dfp"), &web_pack(members));
    package_of(&folder.join("html.dfp"), &simple_plugin(HTML, "HTML"));
    package_of(&folder.join("css.dfp"), &simple_plugin(CSS, "CSS"));
    f.plugins.set_catalog(vec![folder.clone()]);
    folder
}

#[test]
fn a_pack_from_the_catalog_installs_with_its_members_in_one_go() {
    let f = fixture("zh-CN");
    assert!(f.load(&DisabledList::default()).is_empty());
    let folder = catalog(
        &f,
        &format!(
            r#"{{ id = "{HTML}", version = "^1" }}, {{ id = "{CSS}", version = "^1", optional = true }}, {{ id = "org.example.extra", version = "^1", optional = true }}"#
        ),
    );

    let packs = f.plugins.catalog_packs();
    assert_eq!(packs.len(), 1, "only packs, and only ones not installed");
    assert_eq!(packs[0].id.as_str(), WEB_PACK);
    assert_eq!(
        packs[0].label, "Web Pack",
        "in the language the interface shows"
    );
    assert_eq!(packs[0].description.as_deref(), Some("HTML and CSS"));
    assert_eq!(packs[0].members, 3);
    assert!(f.plugins.in_catalog(&folder.join("web.dfp")));
    assert!(!f.plugins.in_catalog(&package(&f, "1.0.0", false)));

    let info = f.plugins.inspect(&folder.join("web.dfp")).expect("inspect");
    let review = info.pack.expect("a pack");
    let members: Vec<(&str, packs::MemberState, bool)> = review
        .members
        .iter()
        .map(|m| (m.id.as_str(), m.state, m.optional))
        .collect();
    assert_eq!(
        members,
        [
            (HTML, packs::MemberState::Available, false),
            (CSS, packs::MemberState::Available, true),
            ("org.example.extra", packs::MemberState::Missing, true),
        ]
    );
    assert_eq!(review.members[0].label.as_deref(), Some("HTML"));
    assert!(review.missing.is_empty());
    assert!(review.size > 0);

    let report = f
        .plugins
        .install(&info.token, &BTreeSet::from([id(CSS)]))
        .expect("install");
    assert!(report.applied);
    assert!(f.user.live(&id(WEB_PACK)).join("plugin.toml").is_file());
    assert!(f.user.live(&id(HTML)).join("plugin.toml").is_file());
    assert!(!f.user.live(&id(CSS)).exists(), "left out");
    assert!(f.state(HTML).is_some() && f.state(CSS).is_none());
    assert!(f.plugins.catalog_packs().is_empty(), "installed now");
    let staging = fs::read_dir(f.user.staging()).map_or(0, Iterator::count);
    assert_eq!(staging, 0, "nothing left staged");
}

#[test]
fn a_pack_missing_a_required_member_installs_nothing() {
    let f = fixture("en-US");
    assert!(f.load(&DisabledList::default()).is_empty());
    let folder = catalog(
        &f,
        &format!(
            r#"{{ id = "{HTML}", version = "^1" }}, {{ id = "org.example.gone", version = "^1" }}"#
        ),
    );
    let info = f.plugins.inspect(&folder.join("web.dfp")).expect("inspect");
    let review = info.pack.expect("a pack");
    assert_eq!(review.missing, [id("org.example.gone")]);

    let error = f
        .plugins
        .install(&info.token, &BTreeSet::new())
        .expect_err("missing member");
    assert_eq!(error.code(), "plugin.pack.install-failed");
    assert!(!f.user.live(&id(WEB_PACK)).exists());
    assert!(!f.user.live(&id(HTML)).exists());
    assert!(f.state(HTML).is_none());
    let staging = fs::read_dir(f.user.staging()).map_or(0, Iterator::count);
    assert_eq!(staging, 0, "nothing left staged");
}

#[test]
fn settings_written_in_the_manifest_make_a_page() {
    let f = fixture("en-US");
    let mut files = maven_files("1.0.0", ">=0.1.0");
    files[0].1.push_str(
        "\n[settings]\npage = { title = \"settings.maven\" }\n[[settings.properties]]\nkey = \"offline\"\ntype = \"boolean\"\ndefault = false\ntitle = \"settings.offline\"\n[[settings.properties]]\nkey = \"home\"\ntype = \"string\"\ndefault = \"\"\n",
    );
    install(&f.bundled, MAVEN, &files);
    assert!(f.load(&DisabledList::default()).is_empty());
    let settings = &f.plugins.targets.settings;
    let page = settings.page("maven").expect("page");
    assert_eq!(page.info.title, "settings.maven");
    let keys: Vec<&str> = page.properties.iter().map(|p| p.key.as_str()).collect();
    assert_eq!(keys, ["maven.offline", "maven.home"]);
    assert_eq!(page.properties[0].value, serde_json::json!(false));
    settings
        .set("maven.offline", serde_json::json!(true))
        .expect("set");
    assert_eq!(
        settings.settings().get("maven.offline"),
        Some(serde_json::json!(true))
    );
}

/// The packs the application ships with name only plugins it ships too, in versions they accept:
/// otherwise a fresh installation would start with a pack missing members.
#[test]
fn the_bundled_packs_name_bundled_members_in_fitting_versions() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let list: toml::Value =
        toml::from_str(&fs::read_to_string(root.join("bundled-plugins.toml")).expect("list"))
            .expect("toml");
    let manifests: Vec<Manifest> = list["plugins"]
        .as_array()
        .expect("plugins")
        .iter()
        .map(|folder| {
            let folder = folder.as_str().expect("folder");
            let file = root
                .join("../../../plugins")
                .join(folder)
                .join("plugin.toml");
            Manifest::parse(&fs::read_to_string(&file).expect("manifest"))
                .unwrap_or_else(|e| panic!("{folder}: {e}"))
        })
        .collect();
    let packs: Vec<&Manifest> = manifests.iter().filter(|m| m.is_pack()).collect();
    assert!(
        packs
            .iter()
            .any(|p| p.id().as_str() == "org.devlive.devforge.pack.java"),
        "the Java Development Pack ships"
    );
    for pack in packs {
        let problems: Vec<String> = devforge_plugin_manifest::validate(pack)
            .into_iter()
            .filter(|d| d.severity == devforge_plugin_manifest::Severity::Error)
            .map(|d| d.problem.to_string())
            .collect();
        assert!(problems.is_empty(), "{}: {problems:?}", pack.id());
        for member in &pack.pack.as_ref().expect("members").members {
            let found = manifests
                .iter()
                .find(|m| m.id() == &member.id)
                .unwrap_or_else(|| {
                    panic!("{} names {}, which does not ship", pack.id(), member.id)
                });
            assert!(
                member.version.matches(&found.plugin.version),
                "{} wants {} {}, which ships as {}",
                pack.id(),
                member.id,
                member.version,
                found.plugin.version
            );
        }
    }
}
