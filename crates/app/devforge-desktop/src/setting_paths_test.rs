use std::sync::Mutex;

use super::*;
use crate::testing::FakeShell;

/// The settings of a plugin with a program it finds, a folder it does not, and a plain text.
fn paths(shell: FakeShell) -> (Arc<SettingsService>, SettingPaths) {
    let platform = PluginId::parse("org.devlive.devforge.platform").expect("id");
    let sample = PluginId::parse("com.example.sample").expect("id");
    let settings = Arc::new(SettingsService::new(&platform, None).expect("service"));
    let schema = json!({ "type": "object", "properties": {
        "tool": { "type": "string", "default": "", "x-choices": "file", "x-detect": "settings" },
        "folder": { "type": "string", "default": "", "x-choices": "directory" },
    } });
    settings
        .add_page(&sample, "sample", "t", None, "sample", &schema)
        .expect("page");
    let paths = SettingPaths::new(Arc::clone(&settings), Arc::new(shell));
    (settings, paths)
}

#[test]
fn a_plugin_finds_the_program_a_setting_names() {
    let shell = FakeShell::default();
    let project = std::path::PathBuf::from("/work/shop");
    let shown = [("main".to_string(), project.clone())];
    shell.projects.lock().expect("projects").extend(shown);
    let (settings, paths) = paths(shell);
    let early = paths.detect("main", "sample.tool").expect_err("no plugins");
    assert_eq!(early.code(), "settings.detect.unavailable");
    let heard = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&heard);
    paths.set_caller(move |plugin, implementation, method, args, _| {
        let asked = json!([plugin, implementation, method, args]);
        kept.lock().expect("heard").push(asked);
        Ok(json!({
            "choices": [{ "value": "/bin/tool", "detail": "1.2" }, { "value": "" }, { "value": 3 }],
            "uses": args["value"].as_str().filter(|v| !v.is_empty()),
        }))
    });
    let found = [json!({ "value": "/bin/tool", "detail": "1.2" })];
    assert_eq!(
        paths.detect("main", "sample.tool").expect("found"),
        json!({ "choices": found, "uses": null, "downloads": false })
    );
    settings.set("sample.tool", json!("/my/tool")).expect("set");
    let answer = paths.detect("other", "sample.tool").expect("found");
    assert_eq!(answer["uses"], "/my/tool");
    let asked = |value: &str, project: Value| {
        let args = json!({ "key": "sample.tool", "value": value, "project": project });
        json!(["com.example.sample", "settings", "detect", args])
    };
    assert_eq!(
        *heard.lock().expect("heard"),
        [asked("", json!(project)), asked("/my/tool", Value::Null)]
    );
}

#[test]
fn only_settings_a_plugin_finds_are_asked_about() {
    let (_, paths) = paths(FakeShell::default());
    assert_eq!(
        paths.detect("main", "sample.folder").expect("nothing"),
        json!({ "choices": [], "uses": null, "downloads": false })
    );
    let unknown = paths.detect("main", "sample.none").expect_err("unknown");
    assert_eq!(unknown.code(), "settings.unknown-key");
}
