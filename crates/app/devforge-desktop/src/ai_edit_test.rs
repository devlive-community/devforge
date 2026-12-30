use std::sync::{Arc, Mutex};

use devforge_ai::{Ai, Backend, Delta, FimRequest, ModelInfo, ProviderDef, Request, StopReason};
use devforge_base::{CancellationToken, PluginId, Result};
use devforge_store::Store;
use serde_json::json;

use super::{Edits, Rewrite, head, tail, unfence};
use crate::ai_egress::{Egress, ROLES};
use crate::settings::SettingsService;

/// Answers with a script, keeping what it was asked.
struct Scripted {
    answer: String,
    seen: Mutex<Vec<Request>>,
    filled: Mutex<Vec<FimRequest>>,
}

impl Backend for Scripted {
    fn stream(
        &self,
        _provider: &ProviderDef,
        _model: &str,
        request: &Request,
        _token: &CancellationToken,
        sink: &mut dyn FnMut(Delta),
    ) -> Result<()> {
        self.seen.lock().expect("seen").push(request.clone());
        sink(Delta::Start { model: "m".into() });
        sink(Delta::Text {
            index: 0,
            text: self.answer.clone(),
        });
        sink(Delta::BlockEnd { index: 0 });
        sink(Delta::Stop {
            reason: StopReason::EndTurn,
        });
        Ok(())
    }

    fn fim(
        &self,
        _provider: &ProviderDef,
        _model: &str,
        request: &FimRequest,
        _token: &CancellationToken,
    ) -> Result<String> {
        self.filled.lock().expect("filled").push(request.clone());
        Ok(format!("{}|{}", self.answer, request.stop.join("")))
    }
}

/// One language, whose comments the prompts of completions follow.
fn languages() -> Arc<crate::languages::Languages> {
    let python = json!({ "id": "python", "extensions": [".py"], "lineComments": ["#"] });
    let plugin = devforge_base::PluginId::parse("com.example.python").expect("id");
    let languages = crate::languages::Languages::default();
    languages.add(crate::languages::language_def(&plugin, &python).expect("python"));
    Arc::new(languages)
}

fn setup(answer: &str) -> (Edits, Arc<SettingsService>, Arc<Scripted>) {
    let platform = PluginId::parse(crate::i18n::PLATFORM).expect("id");
    let settings = Arc::new(SettingsService::new(&platform, None).expect("settings"));
    let egress = Arc::new(
        Egress::new(
            Arc::clone(&settings),
            Arc::new(Store::in_memory().expect("store")),
        )
        .expect("egress"),
    );
    let backend = Arc::new(Scripted {
        answer: answer.into(),
        seen: Mutex::default(),
        filled: Mutex::default(),
    });
    let ai = Arc::new(Ai::new(Arc::clone(&backend) as Arc<dyn Backend>));
    ai.add(ProviderDef {
        id: "com.example.ai.p".into(),
        plugin: PluginId::parse("com.example.ai").expect("id"),
        title: "p".into(),
        implementation: "provider".into(),
        models: vec![
            ModelInfo {
                id: "m".into(),
                title: None,
                context: 100_000,
                max_output: 8_000,
                capabilities: vec![],
                efforts: vec![],
            },
            ModelInfo {
                id: "coder".into(),
                title: None,
                context: 32_000,
                max_output: 2_000,
                capabilities: vec![devforge_ai::Capability::Fim],
                efforts: vec![],
            },
        ],
        dynamic_models: false,
        hosts: vec![],
    });
    settings
        .set(
            ROLES,
            json!({ "chat": { "provider": "com.example.ai.p", "model": "m" } }),
        )
        .expect("set");
    (Edits::new(ai, egress, languages()), settings, backend)
}

fn rewrite(text: &str, start: usize, end: usize) -> Rewrite {
    Rewrite {
        id: "e1".into(),
        workspace: None,
        path: "src/a.rs".into(),
        text: text.into(),
        start,
        end,
        instruction: "rename x to y".into(),
    }
}

#[test]
fn answers_lose_their_fences() {
    assert_eq!(unfence("```rust\nlet y = 1;\n```\n"), "let y = 1;");
    assert_eq!(unfence("let y = 1;"), "let y = 1;");
    assert_eq!(unfence("\n```\na\nb\n```"), "a\nb");
    assert_eq!(tail("a\nb\nc\n", 1), "c\n");
    assert_eq!(head("a\nb\nc\n", 2), "a\nb\n");
}

#[test]
fn a_selection_is_rewritten_with_the_code_around_it() {
    let (edits, _settings, backend) = setup("```rust\nlet y = 1;\n```");
    let text = "fn main() {\n    let x = 1;\n}\n";
    let start = text.find("    let").expect("start");
    let end = text.find("}\n").expect("end");
    let answer = edits
        .rewrite(&rewrite(text, start, end))
        .expect("rewritten");
    assert_eq!(
        answer["text"], "let y = 1;\n",
        "whole lines stay whole lines"
    );
    assert_eq!(
        (answer["start"].as_u64(), answer["end"].as_u64()),
        (Some(start as u64), Some(end as u64))
    );
    let seen = backend.seen.lock().expect("seen");
    let asked = seen[0].messages[0].text();
    assert!(
        asked.contains("<before>\nfn main() {\n</before>"),
        "{asked}"
    );
    assert!(asked.contains("<selection>\n    let x = 1;\n</selection>"));
    assert!(asked.ends_with("What to do: rename x to y"));

    assert_eq!(
        edits
            .rewrite(&rewrite(text, 5, 2))
            .expect_err("range")
            .code(),
        "ai.edit-range-invalid"
    );
    let mut empty = rewrite(text, 0, 0);
    empty.instruction = " ".into();
    assert_eq!(
        edits.rewrite(&empty).expect_err("empty").code(),
        "ai.question-empty"
    );
}

#[test]
fn placeholders_never_replace_secrets() {
    let (edits, _settings, _backend) = setup("let key = \"[REDACTED:aws-access-key]\";");
    let text = "let key = \"AKIAABCDEFGHIJKLMNOP\";\n";
    assert_eq!(
        edits
            .rewrite(&rewrite(text, 0, text.len()))
            .expect_err("redacted")
            .code(),
        "ai.edit-redacted"
    );
}

#[test]
fn commit_messages_come_from_the_diff() {
    let (edits, settings, backend) = setup("Add the parser\n\nIt reads TOML.");
    assert_eq!(
        edits
            .commit_message("c", None, "  ")
            .expect_err("empty")
            .code(),
        "ai.diff-empty"
    );
    let answer = edits
        .commit_message("c", None, "+fn parse() {}\n")
        .expect("message");
    assert_eq!(answer["message"], "Add the parser\n\nIt reads TOML.");
    assert!(
        backend.seen.lock().expect("seen")[0].messages[0]
            .text()
            .contains("+fn parse() {}")
    );
    settings.set(ROLES, json!({})).expect("set");
    assert_eq!(
        edits
            .commit_message("c", None, "+x\n")
            .expect_err("no model")
            .code(),
        "ai.not-configured"
    );
}

#[test]
fn filling_in_asks_only_the_completion_model_and_stays_quiet_otherwise() {
    let (edits, settings, _backend) = setup("x + 1");
    let root = tempfile::tempdir().expect("root");
    std::fs::write(root.path().join(".env"), "KEY=1").expect("env");
    let fill = |name: &str| {
        edits
            .fill(
                Some(root.path()),
                &root.path().join(name),
                "a = ".into(),
                ";".into(),
                Vec::new(),
                64,
                vec!["\n".into()],
                &CancellationToken::new(),
            )
            .expect("fill")
    };
    // Only a chat model: it is not asked to fill in.
    assert_eq!(fill("src/a.rs"), None);
    settings
        .set(
            ROLES,
            json!({ "completion": { "provider": "com.example.ai.p", "model": "m" } }),
        )
        .expect("set");
    // A model that cannot fill in is not asked either.
    assert_eq!(fill("src/a.rs"), None);
    settings
        .set(
            ROLES,
            json!({ "completion": { "provider": "com.example.ai.p", "model": "coder" } }),
        )
        .expect("set");
    assert_eq!(fill("src/a.rs").as_deref(), Some("x + 1|\n"));
    // A file the AI ignore rules keep home is not sent.
    assert_eq!(fill(".env"), None);
}

#[test]
fn other_files_go_along_under_their_names_unless_ignored() {
    let (edits, settings, backend) = setup("1");
    settings
        .set(
            ROLES,
            json!({ "completion": { "provider": "com.example.ai.p", "model": "coder" } }),
        )
        .expect("set");
    let root = tempfile::tempdir().expect("root");
    let at = |name: &str| root.path().join(name);
    edits
        .fill(
            Some(root.path()),
            &at("src/main.py"),
            "x = ".into(),
            "\n".into(),
            vec![
                (at("src/util.py"), "def two():\n    return 2\n".into()),
                (at(".env"), "KEY=secret".into()),
                (
                    std::path::PathBuf::from("/elsewhere/a.py"),
                    "outside".into(),
                ),
            ],
            64,
            Vec::new(),
            &CancellationToken::new(),
        )
        .expect("fill");
    let filled = backend.filled.lock().expect("filled");
    assert_eq!(
        filled[0].prefix,
        "# src/util.py\ndef two():\n    return 2\n\n# src/main.py\nx = "
    );
}

#[test]
fn plugins_ask_the_edit_model_and_hear_nothing_when_they_may_not() {
    let (edits, settings, backend) = setup("```\nlet y = 2;\n```");
    let root = tempfile::tempdir().expect("root");
    let ask = |name: &str| {
        edits
            .ask_for_plugin(
                "p1",
                Some(root.path()),
                &root.path().join(name),
                "predict",
                "code".into(),
                128,
                &[],
            )
            .expect("ask")
    };
    // The chat model stands in for an unset edit model; fences go.
    assert_eq!(ask("src/a.rs").as_deref(), Some("let y = 2;"));
    assert_eq!(
        backend.seen.lock().expect("seen")[0].system[0].text,
        "predict"
    );
    // An ignored file, or no model at all, is not asked about.
    assert_eq!(ask(".env"), None);
    // So is a question holding an ignored file, or one from outside the project.
    let with = |others: &[std::path::PathBuf]| {
        edits
            .ask_for_plugin(
                "p2",
                Some(root.path()),
                root.path(),
                "review",
                "diff".into(),
                128,
                others,
            )
            .expect("ask")
    };
    assert_eq!(
        with(&[root.path().join("src/b.rs")]).as_deref(),
        Some("let y = 2;")
    );
    assert_eq!(
        with(&[root.path().join("src/b.rs"), root.path().join(".env")]),
        None
    );
    assert_eq!(with(&[std::path::PathBuf::from("/elsewhere/c.rs")]), None);
    settings.set(ROLES, json!({})).expect("set");
    assert_eq!(ask("src/a.rs"), None);
    assert_eq!(backend.seen.lock().expect("seen").len(), 2);
}
