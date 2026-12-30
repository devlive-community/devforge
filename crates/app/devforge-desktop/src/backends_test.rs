use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use devforge_base::PluginId;
use devforge_plugin_manager::{DisabledList, Origin, PluginDirs};
use devforge_protocol::{Endpoint, Frame, Message, decode, in_proc_pair};
use serde_json::{Value, json};

use super::{BackendEvents, BackendProviders, Backends, EVENT};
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
use devforge_process_host::HostHandler;

const ECHO: &str = "org.example.echo";

struct Fixture {
    _temp: tempfile::TempDir,
    backends: Arc<Backends>,
    plugins: Arc<Plugins>,
    views: Arc<Views>,
    /// The pages of windows `w1` and `w2`.
    pages: (Endpoint, Endpoint),
    /// Kept so the windows stay connected.
    _windows: Arc<Windows>,
}

fn fixture() -> Fixture {
    let temp = tempfile::tempdir().expect("temp");
    let bundled = PluginDirs::new(temp.path().join("bundled"));
    let dir = bundled.root().join(ECHO);
    fs::create_dir_all(dir.join("bin")).expect("dir");
    fs::write(
        dir.join("plugin.toml"),
        format!(
            "schema = 1\n[plugin]\nid = \"{ECHO}\"\nname = \"plugin.echo.name\"\nversion = \"1.0.0\"\nruntime = \"process\"\nentry = \"bin/echo-plugin{{exe}}\"\n[compatibility]\nplatform = \">=0.1.0\"\n[permissions]\nsecrets = [\"own\"]\n"
        ),
    )
    .expect("manifest");
    let binary = format!("echo-plugin{}", std::env::consts::EXE_SUFFIX);
    fs::copy(echo_plugin(), dir.join("bin").join(binary)).expect("binary");

    let windows: Arc<Windows> = Arc::default();
    let (first, core_first) = in_proc_pair();
    let (second, core_second) = in_proc_pair();
    windows.register("w1", core_first);
    windows.register("w2", core_second);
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
        Arc::clone(&views),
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
        .insert("w1".into(), PathBuf::from("/work/app"));
    Fixture {
        _temp: temp,
        backends: Arc::new(Backends::new(Arc::clone(&plugins), shell)),
        plugins,
        views,
        pages: (first, second),
        _windows: windows,
    }
}

fn next(page: &Endpoint) -> Option<(String, Value)> {
    let frame = page.recv_frame(Some(Duration::from_millis(500))).ok()??;
    let Frame::Text(text) = frame else {
        panic!("expected text");
    };
    match decode(&text).expect("decode") {
        Message::Notification { method, params } => Some((method, params)),
        other => panic!("expected a notification, got {other:?}"),
    }
}

#[test]
fn a_ui_module_reaches_its_plugin_s_own_process() {
    let f = fixture();
    let echo = PluginId::parse(ECHO).expect("id");

    // The first call starts the plugin; it learns where the call came from.
    let answer = f
        .backends
        .call("w1", &echo, "hello", &json!([1, 2]))
        .expect("call");
    assert_eq!(
        answer,
        json!({
            "caller": { "window": "w1", "project": "/work/app" },
            "method": "hello",
            "params": [1, 2],
        })
    );
    // What the plugin emits for a window reaches that window only.
    assert_eq!(
        next(&f.pages.0),
        Some((
            EVENT.to_string(),
            json!({ "plugin": ECHO, "topic": "hello", "data": [1, 2] })
        ))
    );
    assert_eq!(next(&f.pages.1), None);

    // Running plugins hear about windows that closed.
    f.backends.window_closed("w1");
    let last = f
        .backends
        .call("w2", &echo, "lastEvent", &Value::Null)
        .expect("call");
    assert_eq!(last, json!({ "window": "w1" }));

    // Only plugins that are installed and on can be called.
    let error = f
        .backends
        .call(
            "w1",
            &PluginId::parse("org.example.none").expect("id"),
            "x",
            &Value::Null,
        )
        .expect_err("unknown");
    assert_eq!(error.code(), "plugin.not-found");
    f.plugins.set_enabled(&echo, false).expect("disable");
    let error = f
        .backends
        .call("w1", &echo, "hello", &Value::Null)
        .expect_err("disabled");
    assert_eq!(error.code(), "plugin.not-found");
}

#[test]
fn a_declarative_view_takes_its_data_from_its_plugin_s_process() {
    let f = fixture();
    let echo = PluginId::parse(ECHO).expect("id");
    f.views.add(
        "echo.files",
        echo.clone(),
        serde_json::from_value(json!({
            "type": "tree", "id": "files", "source": { "provider": "files" },
            "item": { "text": "name" }
        }))
        .expect("tree"),
        Default::default(),
    );
    f.views
        .set_plugin_providers(Arc::new(BackendProviders(Arc::clone(&f.backends))));
    let (changes, core) = in_proc_pair();
    f.views.listen(core);

    let page = f
        .views
        .data(
            "w1",
            "echo.files",
            "files",
            Some("/work/app/src"),
            "x",
            2,
            10,
        )
        .expect("page");
    assert_eq!(page.total, 1);
    assert_eq!(
        page.items[0],
        json!({
            "name": "files",
            "caller": { "window": "w1", "project": "/work/app" },
            "request": { "parent": "/work/app/src", "query": "x", "offset": 2, "limit": 10 },
        })
    );
    // The plugin said its files changed: the view loads again.
    assert_eq!(
        next(&changes),
        Some((
            crate::views::CHANGED.to_string(),
            json!({ "view": "echo.files" })
        ))
    );
}

#[test]
fn a_structure_provider_s_refresh_reaches_every_page() {
    let f = fixture();
    let events = BackendEvents::new(
        Arc::clone(&f._windows),
        Arc::clone(&f.views),
        Arc::new(Tasks::new()),
        Arc::downgrade(&f.plugins),
    );
    let echo = PluginId::parse(ECHO).expect("id");
    events.notification(&echo, crate::structure::REFRESH, json!({}));
    let stale = Some((
        crate::structure::STALE.to_string(),
        json!({ "plugin": ECHO }),
    ));
    assert_eq!(next(&f.pages.0), stale);
    assert_eq!(next(&f.pages.1), stale);
}

#[test]
fn plugins_read_the_editor_s_text_of_open_files() {
    let f = fixture();
    let dir = tempfile::tempdir().expect("temp");
    let file = dir.path().join("api.http");
    fs::write(&file, "GET /a").expect("write");
    let documents = Arc::new(crate::documents::Documents::new().expect("documents"));
    let events = BackendEvents::new(
        Arc::clone(&f._windows),
        Arc::clone(&f.views),
        Arc::new(Tasks::new()),
        Arc::downgrade(&f.plugins),
    )
    .with_documents(Arc::clone(&documents));
    let echo = PluginId::parse(ECHO).expect("id");
    let ask = |path: &std::path::Path| {
        events
            .request(&echo, "editor/text", json!({ "path": path }))
            .expect("text")
    };
    assert_eq!(ask(&file), Value::Null);
    let id = documents.open("project-1", &file).expect("open").id;
    let change = crate::documents::Change {
        from: 6,
        to: 6,
        insert: "/b".into(),
    };
    documents
        .edit("project-1", id, 0, &[change], None)
        .expect("edit");
    assert_eq!(ask(&file), json!({ "text": "GET /a/b" }));
}

#[test]
fn plugins_keep_secrets_of_their_own_when_permitted() {
    let f = fixture();
    let events = BackendEvents::new(
        Arc::clone(&f._windows),
        Arc::clone(&f.views),
        Arc::new(Tasks::new()),
        Arc::downgrade(&f.plugins),
    )
    .with_secrets(Arc::new(devforge_settings::MemorySecretStore::new()));
    let echo = PluginId::parse(ECHO).expect("id");
    let ask =
        |plugin: &PluginId, method: &str, params: Value| events.request(plugin, method, params);
    assert_eq!(
        ask(&echo, "secrets/get", json!({ "name": "token:github.com" })).expect("none"),
        Value::Null
    );
    ask(
        &echo,
        "secrets/set",
        json!({ "name": "token:github.com", "value": "t0ken" }),
    )
    .expect("set");
    assert_eq!(
        ask(&echo, "secrets/get", json!({ "name": "token:github.com" })).expect("get"),
        json!({ "value": "t0ken" })
    );
    ask(
        &echo,
        "secrets/delete",
        json!({ "name": "token:github.com" }),
    )
    .expect("delete");
    assert_eq!(
        ask(&echo, "secrets/get", json!({ "name": "token:github.com" })).expect("gone"),
        Value::Null
    );
    let stranger = PluginId::parse("org.example.stranger").expect("id");
    let refused = ask(
        &stranger,
        "secrets/get",
        json!({ "name": "token:github.com" }),
    )
    .expect_err("refused");
    assert_eq!(refused.code(), "secrets.not-permitted");
}

#[test]
fn credentials_of_accounts_go_only_to_plugins_permitted_them() {
    let f = fixture();
    let events = BackendEvents::new(
        Arc::clone(&f._windows),
        Arc::clone(&f.views),
        Arc::new(Tasks::new()),
        Arc::downgrade(&f.plugins),
    );
    let echo = PluginId::parse(ECHO).expect("id");
    let refused = events
        .request(
            &echo,
            "accounts/credential",
            json!({ "host": "github.com" }),
        )
        .expect_err("refused");
    assert_eq!(refused.code(), "accounts.not-permitted");
}

#[test]
fn plugins_learn_which_files_the_ai_ignore_rules_keep_home() {
    let f = fixture();
    let dir = tempfile::tempdir().expect("temp");
    fs::create_dir_all(dir.path().join(".devforge")).expect("dir");
    fs::write(dir.path().join(".devforge/aiignore"), "secret/\n").expect("rules");
    let events = BackendEvents::new(
        Arc::clone(&f._windows),
        Arc::clone(&f.views),
        Arc::new(Tasks::new()),
        Arc::downgrade(&f.plugins),
    );
    let echo = PluginId::parse(ECHO).expect("id");
    let answer = events
        .request(
            &echo,
            "ai/ignored",
            json!({ "workspace": dir.path(), "paths": ["src/a.rs", "secret/k.txt", ".env"] }),
        )
        .expect("ignored");
    assert_eq!(answer, json!({ "ignored": ["secret/k.txt", ".env"] }));
}

#[test]
fn only_plugins_allowed_to_set_the_organization_policy_can() {
    let f = fixture();
    let events = BackendEvents::new(
        Arc::clone(&f._windows),
        Arc::clone(&f.views),
        Arc::new(Tasks::new()),
        Arc::downgrade(&f.plugins),
    );
    let echo = PluginId::parse(ECHO).expect("id");
    let refused = events
        .request(
            &echo,
            "ai/organization",
            json!({ "policy": { "enabled": false } }),
        )
        .expect_err("not permitted");
    assert_eq!(refused.code(), "ai.not-permitted");
}

#[test]
fn only_plugins_allowed_to_run_agents_can() {
    let f = fixture();
    let events = BackendEvents::new(
        Arc::clone(&f._windows),
        Arc::clone(&f.views),
        Arc::new(Tasks::new()),
        Arc::downgrade(&f.plugins),
    );
    let echo = PluginId::parse(ECHO).expect("id");
    for (method, params) in [
        (
            "ai/agentStart",
            json!({ "workspace": "/tmp", "text": "go" }),
        ),
        ("ai/agentStatus", json!({ "session": 1 })),
        ("ai/agentStop", json!({ "session": 1 })),
    ] {
        let refused = events
            .request(&echo, method, params)
            .expect_err("not permitted");
        assert_eq!(refused.code(), "ai.not-permitted", "{method}");
    }
}

#[test]
fn agents_of_plugins_run_only_in_folders_of_their_own() {
    let data = tempfile::tempdir().expect("data");
    let tree = data.path().join("worktrees").join("t1");
    std::fs::create_dir_all(&tree).expect("tree");
    let elsewhere = tempfile::tempdir().expect("elsewhere");
    assert!(super::own_folder(Some(data.path()), &tree).is_ok());
    for refused in [
        data.path().to_path_buf(),
        elsewhere.path().to_path_buf(),
        // Climbing out with `..` lands elsewhere once the path is resolved.
        tree.join("..").join("..").join(".."),
        data.path().join("missing"),
    ] {
        let error = super::own_folder(Some(data.path()), &refused).expect_err("refused");
        assert_eq!(
            error.code(),
            "ai.workspace-not-own",
            "{}",
            refused.display()
        );
    }
    assert!(super::own_folder(None, &tree).is_err());
}

#[test]
fn a_plugin_that_reaches_another_computer_opens_its_projects() {
    let f = fixture();
    let shell = Arc::new(FakeShell::default());
    f.plugins.set_shell(Arc::clone(&shell) as _);
    let events = BackendEvents::new(
        Arc::clone(&f._windows),
        Arc::clone(&f.views),
        Arc::new(Tasks::new()),
        Arc::downgrade(&f.plugins),
    );
    let echo = PluginId::parse(ECHO).expect("id");
    let version = events.request(&echo, "remote/version", json!({}));
    assert_eq!(
        version.expect("version"),
        json!({ "version": env!("CARGO_PKG_VERSION") })
    );
    let reach = json!({ "title": "box", "program": "ssh", "args": ["box"] });
    events
        .request(
            &echo,
            "remote/open",
            json!({ "reach": reach, "path": "~/shop" }),
        )
        .expect("opened");
    let shown = shell.remote.lock().expect("remote");
    assert_eq!(shown.len(), 1);
    assert_eq!(
        (shown[0].0.title.as_str(), shown[0].1.as_str()),
        ("box", "~/shop")
    );
}
