use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use devforge_base::PluginId;
use devforge_plugin_manager::{DisabledList, Origin, PluginDirs};
use serde_json::json;

use crate::backends::{BackendEvents, Backends};
use crate::grammars::Grammars;
use crate::i18n::Translations;
use crate::plugin_files::PluginFiles;
use crate::plugins::{Plugins, Targets};
use crate::sessions::Windows;
use crate::settings::SettingsService;
use crate::tasks::Tasks;
use crate::testing::{FakeShell, echo_plugin};
use crate::views::Views;
use crate::workbench::Workbench;

/// Offers the service.
const PROVIDER: &str = "org.example.provider";
/// Offers it too, but the caller does not depend on it.
const OTHER: &str = "org.example.other";
/// Depends on the provider.
const CALLER: &str = "org.example.caller";
/// Depends on nobody.
const STRANGER: &str = "org.example.stranger";
const INTERFACE: &str = "devforge:example/echo@1.0.0";

struct Fixture {
    temp: tempfile::TempDir,
    plugins: Arc<Plugins>,
    _backends: Arc<Backends>,
}

/// A process plugin (the echo plugin) with `more` added to its manifest.
fn plugin(dirs: &PluginDirs, id: &str, more: &str) {
    let dir = dirs.root().join(id);
    fs::create_dir_all(dir.join("bin")).expect("dir");
    fs::write(
        dir.join("plugin.toml"),
        format!(
            "schema = 1\n[plugin]\nid = \"{id}\"\nname = \"plugin.echo.name\"\nversion = \"1.0.0\"\nruntime = \"process\"\nentry = \"bin/echo-plugin{{exe}}\"\n[compatibility]\nplatform = \">=0.1.0\"\n{more}"
        ),
    )
    .expect("manifest");
    let binary = format!("echo-plugin{}", std::env::consts::EXE_SUFFIX);
    fs::copy(echo_plugin(), dir.join("bin").join(binary)).expect("binary");
}

fn fixture() -> Fixture {
    let temp = tempfile::tempdir().expect("temp");
    let bundled = PluginDirs::new(temp.path().join("bundled"));
    plugin(
        &bundled,
        PROVIDER,
        &format!("[[services]]\ninterface = \"{INTERFACE}\"\nimpl = \"svc\"\n"),
    );
    plugin(
        &bundled,
        OTHER,
        &format!("[[services]]\ninterface = \"{INTERFACE}\"\nimpl = \"other\"\n"),
    );
    plugin(
        &bundled,
        CALLER,
        &format!("[dependencies]\n\"{PROVIDER}\" = \">=1.0.0\"\n"),
    );
    plugin(&bundled, STRANGER, "");

    let windows: Arc<Windows> = Arc::default();
    let views = Arc::new(Views::new());
    let plugins = Arc::new(Plugins::new(Targets {
        translations: Arc::new(Translations::new(vec!["en-US".into()]).expect("translations")),
        menus: Arc::default(),
        workbench: Arc::new(Workbench::new()),
        grammars: Arc::new(Grammars::new()),
        themes: Arc::default(),
        icon_themes: Arc::default(),
        views: Arc::clone(&views),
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
    plugins.set_backend_host(Arc::new(BackendEvents::new(
        Arc::clone(&windows),
        views,
        Arc::new(Tasks::new()),
        Arc::downgrade(&plugins),
    )));
    let user = PluginDirs::new(temp.path().join("user"));
    fs::create_dir_all(user.root()).expect("user root");
    let disabled = DisabledList::load(user.disabled_list()).expect("disabled list");
    let problems = plugins.load(
        &[(user, Origin::User), (bundled, Origin::Bundled)],
        &disabled,
    );
    assert!(problems.is_empty(), "{problems:?}");
    let shell = Arc::new(FakeShell::default());
    shell
        .projects
        .lock()
        .expect("projects")
        .insert("w1".into(), PathBuf::from("/work"));
    Fixture {
        temp,
        _backends: Arc::new(Backends::new(Arc::clone(&plugins), shell)),
        plugins,
    }
}

fn id(text: &str) -> PluginId {
    PluginId::parse(text).expect("id")
}

#[test]
fn a_plugin_calls_the_service_of_its_dependency() {
    let f = fixture();
    let answer = f
        .plugins
        .service_request(
            &id(CALLER),
            "services/call",
            json!({ "interface": INTERFACE, "method": "echo", "args": { "n": 1 }, "timeoutMs": 5000 }),
        )
        .expect("call");
    assert_eq!(answer["plugin"], PROVIDER);
    assert_eq!(answer["implementation"], "svc");
    assert_eq!(answer["method"], "echo");
    assert_eq!(answer["args"], json!({ "n": 1 }));
    // The IDE says who calls, and where that plugin is installed.
    assert_eq!(answer["caller"]["plugin"], CALLER);
    assert_eq!(
        PathBuf::from(answer["caller"]["dir"].as_str().expect("dir")),
        f.temp.path().join("bundled").join(CALLER)
    );
    assert!(f.plugins.running_plugins().contains(&id(PROVIDER)));
    assert!(!f.plugins.running_plugins().contains(&id(OTHER)));
}

#[test]
fn only_dependencies_are_reached() {
    let f = fixture();
    let error = f
        .plugins
        .call_service(
            &id(STRANGER),
            INTERFACE,
            "echo",
            &json!({}),
            Duration::from_secs(5),
        )
        .expect_err("no dependency offers it");
    assert_eq!(error.code(), "services.not-found");
    let error = f
        .plugins
        .call_service(
            &id(CALLER),
            "devforge:example/none@1.0.0",
            "echo",
            &json!({}),
            Duration::from_secs(5),
        )
        .expect_err("nobody offers it");
    assert_eq!(error.code(), "services.not-found");
    assert!(f.plugins.running_plugins().is_empty());
}

#[test]
fn a_service_tells_only_plugins_that_depend_on_it_about_their_calls() {
    let f = fixture();
    let note = |from: &str, to: &str| {
        f.plugins.service_note(
            &id(from),
            json!({ "plugin": to, "data": { "key": "k", "text": "line" } }),
        )
    };
    assert_eq!(
        note(PROVIDER, CALLER).expect("caller depends on it"),
        id(CALLER)
    );
    for (from, to) in [
        (PROVIDER, STRANGER),
        (OTHER, CALLER),
        (PROVIDER, "not an id"),
        (PROVIDER, "org.example.gone"),
    ] {
        let error = note(from, to).expect_err("denied");
        assert_eq!(error.code(), "services.note-denied", "{from} → {to}");
    }
}
