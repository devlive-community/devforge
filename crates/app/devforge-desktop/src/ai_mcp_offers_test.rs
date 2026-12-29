use std::time::Duration;

use devforge_base::{CancellationToken, PluginId};
use devforge_settings::MemorySecretStore;
use devforge_store::Store;
use serde_json::json;

use super::*;
use crate::ai_egress::Egress;
use crate::ai_mcp::SERVERS;
use crate::settings::SettingsService;

fn prompt(arguments: Value) -> McpPrompt {
    serde_json::from_value(json!({ "name": "p", "arguments": arguments })).expect("prompt")
}

#[test]
fn words_become_arguments_by_name_and_in_order() {
    let p = prompt(json!([{ "name": "branch", "required": true }, { "name": "style" }]));
    let given = |words: &str| Value::Object(arguments(&p, words).expect("arguments"));
    assert_eq!(
        given("main short and dry"),
        json!({ "branch": "main", "style": "short and dry" })
    );
    assert_eq!(
        given("style=dry main"),
        json!({ "branch": "main", "style": "dry" })
    );
    assert_eq!(
        given("\"my branch\" dry"),
        json!({ "branch": "my branch", "style": "dry" })
    );
    assert_eq!(given("a=b"), json!({ "branch": "a=b" }));
    let error = arguments(&p, "style=dry").expect_err("missing");
    assert_eq!(error.code(), "mcp.prompt-arguments");
    assert!(
        arguments(&prompt(json!([])), "left out")
            .expect("none")
            .is_empty()
    );
}

#[test]
fn an_address_is_written_so_that_a_mention_holds_all_of_it() {
    assert_eq!(written("file:///a%20b.md"), "file:///a%20b.md");
    assert_eq!(written("note://a b"), "note://a%20b");
    assert_eq!(written("note://what?"), "note://what%3F");
    assert_eq!(written("note://你，我"), "note://你%EF%BC%8C我");
}

/// With the fake server of `mcp_test.rs`, this test program run again.
#[test]
fn what_a_server_offers_is_used_and_listed_again_once_it_changes() {
    let platform = PluginId::parse(crate::i18n::PLATFORM).expect("id");
    let settings = Arc::new(SettingsService::new(&platform, None).expect("settings"));
    let store = Arc::new(Store::in_memory().expect("store"));
    let egress = Arc::new(Egress::new(Arc::clone(&settings), store).expect("egress"));
    let servers = McpServers::new(
        Arc::clone(&settings),
        egress,
        Arc::new(MemorySecretStore::new()),
        |_| Err(Error::new("offline")),
    );
    assert!(!servers.any());
    settings
        .set(
            SERVERS,
            json!({ "fake": {
                "command": std::env::current_exe().expect("exe").to_string_lossy(),
                "args": ["--exact", "mcp::tests::fake_server", "--nocapture", "--test-threads=1"],
                "env": { "DEVFORGE_MCP_FAKE": "1" }
            } }),
        )
        .expect("set");
    assert!(servers.any());
    let root = tempfile::tempdir().expect("root");
    let root = root.path();

    let offered = servers.resources(root);
    assert_eq!(offered[0].argument, "fake:note://a%20b");
    let item = servers.resource(root, &offered[0].argument).expect("read");
    assert_eq!(item.title, "fake: Note A");
    assert_eq!(item.text, "at \"note://a b\"");
    let error = servers.resource(root, "none:x").expect_err("unknown");
    assert_eq!(error.code(), "mcp.resource-unknown");

    assert_eq!(servers.prompts(root)[0].arguments, "<who>");
    let called = |text: &str| servers.called(root, text);
    let told = called("/fake:greet Ada").expect("prompt").expect("told");
    assert!(told.contains("Greet \"Ada\""), "{told}");
    assert_eq!(called("/review it").expect("other"), None);
    assert_eq!(called("/none:greet").expect("other"), None);
    let error = called("/fake:greet").expect_err("missing");
    assert_eq!(error.code(), "mcp.prompt-arguments");

    let call = |name: &str| {
        let connected = servers.named(root, "fake").expect("named").expect("fake");
        let (wait, token) = (Duration::from_secs(20), CancellationToken::new());
        let _ = connected.client.call_tool(name, &json!({}), wait, &token);
    };
    assert_eq!(servers.tools(root).len(), 1);
    call("grow");
    assert_eq!(servers.tools(root).len(), 2);
    // One that stopped is started again, as it was at first.
    call("leave");
    assert_eq!(servers.tools(root).len(), 1);
}
