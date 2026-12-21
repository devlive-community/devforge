use std::sync::mpsc;

use devforge_ai::{Backend, Delta, Message, Options, Request};
use devforge_base::{CancellationToken, PluginId};
use devforge_plugin_manifest::Manifest;
use serde_json::json;

use super::{Piece, PluginBackend, provider_def};
use crate::sessions::lock;

fn manifest() -> Manifest {
    Manifest::parse(
        r#"schema = 1
[plugin]
id = "com.example.ai"
name = "plugin.name"
version = "1.0.0"
[compatibility]
platform = ">=0.1.0"
"#,
    )
    .expect("manifest")
}

#[test]
fn providers_declare_their_code_and_models() {
    let provider = provider_def(
        &manifest(),
        &json!({
            "id": "cloud",
            "title": "provider.cloud",
            "impl": "provider",
            "hosts": ["api.example.com"],
            "models": [{
                "id": "big", "context": 200000, "maxOutput": 8192,
                "capabilities": ["tools", "thinking"], "efforts": ["low", "high"]
            }]
        }),
    )
    .expect("provider");
    assert_eq!(provider.id, "com.example.ai.cloud");
    assert_eq!(super::local_id(&provider), "cloud");
    assert_eq!(provider.models[0].max_output, 8192);
    assert!(provider.models[0].can(devforge_ai::Capability::Tools));

    for payload in [
        json!({ "id": "x", "title": "t", "impl": "p" }),
        json!({ "id": "x y", "title": "t", "impl": "p", "dynamicModels": true }),
        json!({ "id": "x", "title": "t", "impl": "p", "models": [{ "id": "m", "context": 0, "maxOutput": 1 }] }),
        json!({ "id": "x", "title": "t", "impl": "p", "dynamicModels": true, "other": 1 }),
    ] {
        let error = provider_def(&manifest(), &payload).expect_err("invalid");
        assert_eq!(error.code(), "plugin.extension.invalid", "{payload}");
    }
}

#[test]
fn deltas_reach_only_the_stream_of_the_plugin_that_answers() {
    let backend = PluginBackend::default();
    let owner = PluginId::parse("com.example.ai").expect("id");
    let other = PluginId::parse("com.example.other").expect("id");
    let (sender, pieces) = mpsc::channel();
    lock(&backend.streams).insert("ai-1".into(), (owner.clone(), sender));
    let text = |t: &str| json!({ "type": "text", "index": 0, "text": t });
    backend.note(&owner, json!({ "stream": "ai-1", "delta": text("a") }));
    backend.note(
        &owner,
        json!({ "stream": "ai-1", "deltas": [text("b"), text("c")] }),
    );
    backend.note(
        &other,
        json!({ "stream": "ai-1", "delta": text("not yours") }),
    );
    backend.note(
        &owner,
        json!({ "stream": "ai-9", "delta": text("no such stream") }),
    );
    backend.note(
        &owner,
        json!({ "stream": "ai-1", "delta": { "type": "nonsense" } }),
    );
    let got: Vec<String> = pieces
        .try_iter()
        .filter_map(|piece| match piece {
            Piece::Delta(Delta::Text { text, .. }) => Some(text),
            _ => None,
        })
        .collect();
    assert_eq!(got, ["a", "b", "c"]);
}

#[test]
fn without_plugins_no_provider_is_reachable() {
    let backend = PluginBackend::default();
    let provider = provider_def(
        &manifest(),
        &json!({ "id": "p", "title": "t", "impl": "provider", "dynamicModels": true }),
    )
    .expect("provider");
    let request = Request {
        system: vec![],
        messages: vec![Message::user("hi")],
        tools: vec![],
        max_tokens: 10,
        options: Options::default(),
    };
    let error = backend
        .stream(
            &provider,
            "m",
            &request,
            &CancellationToken::new(),
            &mut |_| {},
        )
        .expect_err("no plugins");
    assert_eq!(error.code(), "ai.provider-unavailable");
}
