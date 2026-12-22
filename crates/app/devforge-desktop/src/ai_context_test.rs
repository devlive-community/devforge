use std::sync::Arc;

use devforge_ai::{ContextItem, Layer, Origin, Priority};
use devforge_base::{Error, PluginId, Result};
use devforge_plugin_manifest::Manifest;
use devforge_store::Store;
use serde_json::{Value, json};

use super::{AI_CONTEXT_POINT, AiContext, Mention, provider_def};
use crate::ai_egress::{Egress, WEB};
use crate::settings::SettingsService;

fn egress() -> (Egress, Arc<SettingsService>) {
    let platform = PluginId::parse(crate::i18n::PLATFORM).expect("id");
    let settings = Arc::new(SettingsService::new(&platform, None).expect("settings"));
    (
        Egress::new(
            Arc::clone(&settings),
            Arc::new(Store::in_memory().expect("store")),
        )
        .expect("egress"),
        settings,
    )
}

fn manifest() -> Manifest {
    Manifest::parse(
        r#"schema = 1
[plugin]
id = "com.example.web"
name = "plugin.name"
version = "1.0.0"
[compatibility]
platform = ">=0.1.0"
"#,
    )
    .expect("manifest")
}

fn mention(mention: &str, argument: &str) -> Mention {
    Mention {
        mention: mention.into(),
        argument: Some(argument.into()),
        after: None,
    }
}

#[test]
fn providers_declare_new_mentions_only() {
    let manifest = manifest();
    let web = provider_def(&manifest, &json!({ "id": "web", "mention": "web", "title": "web.title", "impl": "pages", "argument": "web.url", "network": true }))
        .expect("provider");
    assert_eq!(web.id, "com.example.web.web");
    for (payload, why) in [
        (
            json!({ "id": "f", "mention": "file", "title": "t", "impl": "i" }),
            "taken",
        ),
        (
            json!({ "id": "f", "mention": "Web Page", "title": "t", "impl": "i" }),
            "not a word",
        ),
        (
            json!({ "id": "f", "mention": "w", "title": "t", "impl": "i", "extra": 1 }),
            "unknown field",
        ),
    ] {
        let error = provider_def(&manifest, &payload).expect_err(why);
        assert_eq!(error.code(), "plugin.extension.invalid", "{why}");
        assert_eq!(
            error.param("point"),
            Some(&devforge_base::ParamValue::Text(AI_CONTEXT_POINT.into()))
        );
    }
    let context = AiContext::default();
    context.add(web);
    let kinds: Vec<String> = context.mentions().into_iter().map(|k| k.mention).collect();
    assert_eq!(
        kinds,
        [
            "file",
            "folder",
            "symbol",
            "problems",
            "selection",
            "run",
            "web"
        ]
    );
    context.remove_plugin(manifest.id());
    assert_eq!(context.mentions().len(), 6);
}

#[test]
fn files_folders_and_symbols_are_read_and_ignored_files_kept_home() {
    let (egress, _settings) = egress();
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path();
    std::fs::create_dir_all(root.join("src/deep")).expect("dir");
    std::fs::write(root.join("src/a.rs"), "one\ntwo\nthree\nfour\n").expect("write");
    std::fs::write(root.join("src/deep/b.rs"), "fn b() {}\n").expect("write");
    std::fs::write(root.join(".env"), "KEY=1").expect("write");
    let context = AiContext::default();
    context.set_open_text(|path| {
        path.ends_with("src/deep/b.rs")
            .then(|| "fn b() { /* unsaved */ }\n".to_string())
    });
    context.set_problems(|_root, ignore| {
        assert!(ignore.ignores(".env"), "the rules are handed on");
        "src/a.rs:1: error: no".into()
    });
    let b = root.join("src/deep/b.rs");
    context.set_symbols(move |_root, query, _limit| {
        if query == "b" {
            vec![("b".into(), b.clone(), 3)]
        } else {
            vec![]
        }
    });

    let gathered = context
        .gather(
            &egress,
            Some(root),
            &[
                mention("file", "src/a.rs:2-3"),
                mention("folder", ""),
                mention("symbol", "b"),
                mention("problems", ""),
            ],
            vec![],
            10_000,
        )
        .expect("gathered");
    let items = &gathered.budgeted.items;
    assert_eq!(items.len(), 4);
    let problems = items.iter().find(|i| i.kind == "problems");
    assert_eq!(problems.expect("problems").text, "src/a.rs:1: error: no");
    let file = items.iter().find(|i| i.kind == "file").expect("file");
    assert_eq!(file.text, "two\nthree");
    assert_eq!(
        file.origin.as_ref().map(Origin::label).as_deref(),
        Some("src/a.rs:2-3")
    );
    let folder = items.iter().find(|i| i.kind == "folder").expect("folder");
    assert_eq!(
        folder.text, "src/\n  a.rs\n  deep/\n    b.rs",
        "the .env file is kept home"
    );
    let symbol = items.iter().find(|i| i.kind == "symbol").expect("symbol");
    assert!(
        symbol.text.contains("unsaved"),
        "open editors win over the disk"
    );

    let error = context
        .gather(
            &egress,
            Some(root),
            &[mention("file", ".env")],
            vec![],
            10_000,
        )
        .expect_err("ignored");
    assert_eq!(error.code(), "ai.policy-blocked");
    let error = context
        .gather(&egress, None, &[mention("file", "a")], vec![], 10_000)
        .expect_err("no workspace");
    assert_eq!(error.code(), "ai.workspace-required");
    let error = context
        .gather(
            &egress,
            Some(root),
            &[mention("nothing", "")],
            vec![],
            10_000,
        )
        .expect_err("unknown");
    assert_eq!(error.code(), "ai.mention-unknown");

    let selection = |path: &str| ContextItem {
        kind: "selection".into(),
        title: path.into(),
        text: "x".into(),
        origin: Some(Origin {
            path: path.into(),
            lines: Some((1, 1)),
        }),
        priority: Priority::Focus,
        weight: 1.0,
        truncated: false,
    };
    let gathered = context
        .gather(
            &egress,
            Some(root),
            &[],
            vec![selection("src/a.rs"), selection(".env.local")],
            10_000,
        )
        .expect("gathered");
    assert_eq!(gathered.budgeted.items.len(), 1);
    assert_eq!(gathered.blocked, vec![".env.local".to_string()]);
}

#[test]
fn plugin_mentions_are_asked_and_network_ones_follow_the_policy() {
    let (egress, settings) = egress();
    let context = AiContext::default();
    context.add(
        provider_def(&manifest(), &json!({ "id": "web", "mention": "web", "title": "t", "impl": "pages", "network": true })).expect("provider"),
    );
    context.set_caller(|plugin, implementation, method, args: &Value, _timeout| -> Result<Value> {
        assert_eq!((plugin.as_str(), implementation, method), ("com.example.web", "pages", "provide"));
        if args["argument"] == "nowhere" {
            return Err(Error::new("web.not-found"));
        }
        Ok(json!([{ "kind": "web", "title": args["argument"], "text": "page", "priority": "recent" }]))
    });
    let error = context
        .gather(
            &egress,
            None,
            &[mention("web", "https://example.com")],
            vec![],
            1000,
        )
        .expect_err("web off");
    assert_eq!(error.code(), "ai.web-disabled");
    settings.set(WEB, json!(true)).expect("set");
    let error = context
        .gather(&egress, None, &[mention("web", "nowhere")], vec![], 1000)
        .expect_err("not found");
    assert_eq!(error.code(), "web.not-found");
    let told = serde_json::to_value(&error).expect("json");
    assert_eq!(
        told["params"]["plugin"], "com.example.web",
        "whose words to show"
    );
    let gathered = context
        .gather(
            &egress,
            None,
            &[mention("web", "https://example.com")],
            vec![],
            1000,
        )
        .expect("gathered");
    assert_eq!(gathered.budgeted.items[0].title, "https://example.com");
    assert_eq!(
        gathered.budgeted.items[0].priority,
        Priority::Mentioned,
        "mentioned, whatever the plugin said"
    );
    egress.set_organization(Some(Layer {
        enabled: Some(false),
        ..Layer::default()
    }));
    assert_eq!(
        context
            .gather(&egress, None, &[], vec![], 1000)
            .expect_err("off")
            .code(),
        "ai.disabled"
    );
}

#[test]
fn a_mention_written_with_a_space_finds_what_the_project_has() {
    let (egress, _settings) = egress();
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path().join("project");
    std::fs::create_dir_all(root.join("src")).expect("dir");
    std::fs::write(root.join("docker-compose.yml"), "services:\n").expect("write");
    std::fs::write(root.join("src/a.rs"), "one\ntwo\n").expect("write");
    std::fs::write(root.join(".env"), "KEY=1").expect("write");
    std::fs::write(dir.path().join("outside.txt"), "private").expect("write");
    let context = AiContext::default();
    let asked = |kind: &str, after: Option<&str>| {
        let mention = Mention {
            mention: kind.into(),
            argument: None,
            after: after.map(str::to_string),
        };
        context
            .gather(&egress, Some(&root), &[mention], vec![], 10_000)
            .map(|gathered| gathered.budgeted.items[0].text.clone())
            .map_err(|error| error.code().to_string())
    };
    let ok = |text: &str| Ok(text.to_string());
    let failed = |code: &str| Err(code.to_string());
    assert_eq!(
        asked("file", Some("docker-compose.yml 完善吗")),
        ok("services:\n")
    );
    assert_eq!(
        asked("file", Some("docker-compose.yml，完善吗")),
        ok("services:\n")
    );
    assert_eq!(asked("file", Some("src/a.rs:2-2 ok?")), ok("two"));
    assert_eq!(asked("folder", Some("src please")), ok("a.rs"));
    // Not a name of the project's: a folder is the project, a file must be said.
    assert!(
        asked("folder", Some("explain"))
            .expect("root")
            .contains("src/")
    );
    assert_eq!(asked("file", Some("完善吗")), failed("ai.mention-argument"));
    assert_eq!(asked("file", None), failed("ai.mention-argument"));
    assert_eq!(asked("symbol", None), failed("ai.mention-argument"));
    assert_eq!(
        asked("file", Some("../outside.txt")),
        failed("ai.mention-argument")
    );
    assert_eq!(asked("file", Some(".env")), failed("ai.policy-blocked"));
    let folder = context
        .gather(
            &egress,
            Some(&root),
            &[mention("file", "src")],
            vec![],
            10_000,
        )
        .expect_err("a folder");
    assert_eq!(folder.code(), "ai.context-is-folder");
}
