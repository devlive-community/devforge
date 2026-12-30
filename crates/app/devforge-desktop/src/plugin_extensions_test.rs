use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use devforge_base::PluginId;
use devforge_plugin_manager::{DisabledList, Origin, PluginDirs};
use serde_json::{Value, json};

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

/// Declares the point.
const OWNER: &str = "org.example.owner";
/// Contributes code and data to it.
const PROVIDER: &str = "org.example.provider";
/// Contributes to it too, without being asked anything.
const OTHER: &str = "org.example.other";
const POINT: &str = "org.example.owner.providers";

struct Fixture {
    _temp: tempfile::TempDir,
    plugins: Arc<Plugins>,
    backends: Arc<Backends>,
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
        OWNER,
        "[[extension-points]]\nname = \"providers\"\ndynamic = true\ndeclarative = true\n",
    );
    plugin(
        &bundled,
        PROVIDER,
        &format!(
            "[[extensions.\"{POINT}\"]]\nid = \"jdk\"\nimpl = \"jdk-provider\"\nkind = \"jdk\"\n\
             [[extensions.\"{POINT}\"]]\nid = \"maven\"\nimpl = \"maven-provider\"\nkind = \"maven\"\n\
             [[extensions.\"{POINT}\"]]\nid = \"notes\"\nkind = \"none\"\n"
        ),
    );
    plugin(
        &bundled,
        OTHER,
        &format!("[[extensions.\"{POINT}\"]]\nid = \"node\"\nimpl = \"node\"\n"),
    );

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
        _temp: temp,
        backends: Arc::new(Backends::new(Arc::clone(&plugins), shell)),
        plugins,
    }
}

fn id(text: &str) -> PluginId {
    PluginId::parse(text).expect("id")
}

#[test]
fn the_owner_lists_what_is_contributed_to_its_point() {
    let f = fixture();
    let listed = f.plugins.contributions(&id(OWNER), POINT).expect("list");
    let summary: Vec<(String, Option<String>, bool)> = listed
        .iter()
        .map(|c| (c.plugin.to_string(), c.id.clone(), c.callable))
        .collect();
    assert_eq!(summary.len(), 4);
    assert!(summary.contains(&(PROVIDER.into(), Some("jdk".into()), true)));
    assert!(summary.contains(&(PROVIDER.into(), Some("notes".into()), false)));
    assert!(summary.contains(&(OTHER.into(), Some("node".into()), true)));
    let jdk = listed
        .iter()
        .find(|c| c.id.as_deref() == Some("jdk"))
        .expect("jdk");
    assert_eq!(jdk.data["kind"], "jdk");
    // Listing starts nobody.
    assert!(f.plugins.running_plugins().is_empty());
}

#[test]
fn the_owner_calls_one_extension_which_starts_its_plugin() {
    let f = fixture();
    let answer = f
        .plugins
        .call_contribution(
            &id(OWNER),
            POINT,
            &id(PROVIDER),
            Some("maven"),
            "detect",
            &json!({ "deep": true }),
        )
        .expect("call");
    assert_eq!(
        answer,
        json!({ "plugin": PROVIDER, "implementation": "maven-provider", "method": "detect", "args": { "deep": true } })
    );
    assert_eq!(f.plugins.running_plugins(), vec![id(PROVIDER)]);
    // A plugin with a single callable extension needs no id.
    let answer = f
        .plugins
        .call_contribution(&id(OWNER), POINT, &id(OTHER), None, "detect", &Value::Null)
        .expect("call");
    assert_eq!(answer["implementation"], "node");
}

#[test]
fn only_the_owner_reaches_the_extensions_and_only_callable_ones() {
    let f = fixture();
    let code =
        |result: devforge_base::Result<Value>| result.expect_err("refused").code().to_string();
    let list = f
        .plugins
        .contributions(&id(OTHER), POINT)
        .expect_err("not the owner");
    assert_eq!(list.code(), "extensions.not-owner");
    assert_eq!(
        code(f.plugins.call_contribution(
            &id(OTHER),
            POINT,
            &id(PROVIDER),
            Some("jdk"),
            "m",
            &Value::Null
        )),
        "extensions.not-owner"
    );
    assert_eq!(
        code(f.plugins.call_contribution(
            &id(OWNER),
            "org.example.owner.nothing",
            &id(PROVIDER),
            None,
            "m",
            &Value::Null
        )),
        "extensions.point-unknown"
    );
    assert_eq!(
        code(f.plugins.call_contribution(
            &id(OWNER),
            POINT,
            &id(PROVIDER),
            Some("gradle"),
            "m",
            &Value::Null
        )),
        "extensions.not-found"
    );
    assert_eq!(
        code(f.plugins.call_contribution(
            &id(OWNER),
            POINT,
            &id(PROVIDER),
            Some("notes"),
            "m",
            &Value::Null
        )),
        "extensions.not-callable"
    );
    assert_eq!(
        code(f.plugins.call_contribution(
            &id(OWNER),
            POINT,
            &id(PROVIDER),
            None,
            "m",
            &Value::Null
        )),
        "extensions.ambiguous"
    );
    assert!(f.plugins.running_plugins().is_empty());
}

#[test]
fn a_point_owner_acts_only_for_its_contributors() {
    let f = fixture();
    assert!(f.plugins.contributes_to(&id(OWNER), &id(PROVIDER)));
    assert!(f.plugins.contributes_to(&id(OWNER), &id(OTHER)));
    assert!(!f.plugins.contributes_to(&id(PROVIDER), &id(OWNER)));
    assert!(!f.plugins.contributes_to(&id(OTHER), &id(PROVIDER)));
    let own = crate::plugin_network::granted_to(&id(OWNER), &json!({ "url": "u" })).expect("own");
    assert_eq!(own, id(OWNER));
    let other = crate::plugin_network::granted_to(&id(OWNER), &json!({ "onBehalfOf": PROVIDER }))
        .expect("other");
    assert_eq!(other, id(PROVIDER));
}

#[test]
fn a_plugin_process_calls_another_through_the_ide() {
    let f = fixture();
    // The owner's UI asks the owner's process to ask the IDE.
    let ask = |method: &str, params: Value| {
        f.backends.call(
            "w1",
            &id(OWNER),
            "host",
            &json!({ "method": method, "params": params }),
        )
    };
    let listed = ask("extensions/list", json!({ "point": POINT })).expect("list");
    assert_eq!(listed.as_array().map(Vec::len), Some(4));
    let answer = ask(
        "extensions/call",
        json!({ "point": POINT, "plugin": PROVIDER, "id": "jdk", "method": "detect", "args": [1] }),
    )
    .expect("call");
    assert_eq!(answer["plugin"], PROVIDER);
    assert_eq!(answer["implementation"], "jdk-provider");
    assert_eq!(answer["args"], json!([1]));

    // The provider's process may not reach the owner's point.
    let refused = f
        .backends
        .call(
            "w1",
            &id(PROVIDER),
            "host",
            &json!({ "method": "extensions/list", "params": { "point": POINT } }),
        )
        .expect_err("refused");
    assert_eq!(refused.code(), "extensions.not-owner");
}
