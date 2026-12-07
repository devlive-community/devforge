use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use devforge_base::PluginId;
use devforge_plugin_manager::{DisabledList, Origin, PluginDirs};
use devforge_protocol::{Endpoint, Frame, Message, decode, in_proc_pair};
use serde_json::{Value, json};

use super::{BackendEvents, Backends, EVENT};
use crate::grammars::Grammars;
use crate::i18n::Translations;
use crate::plugin_files::PluginFiles;
use crate::plugins::{Plugins, Targets};
use crate::sessions::Windows;
use crate::settings::SettingsService;
use crate::testing::{FakeShell, echo_plugin};
use crate::views::Views;
use crate::workbench::Workbench;

const ECHO: &str = "org.example.echo";

struct Fixture {
    _temp: tempfile::TempDir,
    backends: Backends,
    plugins: Arc<Plugins>,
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
            "schema = 1\n[plugin]\nid = \"{ECHO}\"\nname = \"plugin.echo.name\"\nversion = \"1.0.0\"\nruntime = \"process\"\nentry = \"bin/echo-plugin{{exe}}\"\n[compatibility]\nplatform = \">=0.1.0\"\n"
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
    let plugins = Arc::new(Plugins::new(Targets {
        translations: Arc::new(Translations::new(vec!["en-US".into()]).expect("translations")),
        menus: Arc::default(),
        workbench: Arc::new(Workbench::new()),
        grammars: Arc::new(Grammars::new()),
        views: Arc::new(Views::new()),
        files: Arc::new(PluginFiles::new()),
        settings: Arc::new(
            SettingsService::new(&PluginId::parse(crate::i18n::PLATFORM).expect("id"), None)
                .expect("settings"),
        ),
    }));
    plugins.set_backend_host(Arc::new(BackendEvents::new(Arc::clone(&windows))));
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
        backends: Backends::new(Arc::clone(&plugins), shell),
        plugins,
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
