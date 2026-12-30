use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use devforge_ai::{Ai, Backend, Delta, Embeddings, Ignore, ProviderDef, Request};
use devforge_base::{CancellationToken, Error, PluginId, Result};
use devforge_store::Store;
use serde_json::json;

use super::{AGENT_TIME, Meaning, SearchMeaning, TOOL, alike, small};
use crate::ai_egress::Egress;
use crate::ai_tools::{AgentTool, Progress, ToolCx};
use crate::settings::SettingsService;

/// A model whose vectors count a few words, and keeps the texts it got.
#[derive(Default)]
struct Counting {
    seen: Mutex<Vec<String>>,
    fails: AtomicBool,
}

impl Backend for Counting {
    fn stream(
        &self,
        _provider: &ProviderDef,
        _model: &str,
        _request: &Request,
        _token: &CancellationToken,
        _sink: &mut dyn FnMut(Delta),
    ) -> Result<()> {
        Err(Error::new("ai.request-invalid"))
    }

    fn embed(
        &self,
        _provider: &ProviderDef,
        _model: &str,
        texts: &[String],
        _token: &CancellationToken,
    ) -> Result<Embeddings> {
        if self.fails.load(Ordering::Relaxed) {
            return Err(Error::new("ai.unauthorized"));
        }
        self.seen.lock().expect("seen").extend_from_slice(texts);
        let vectors = texts
            .iter()
            .map(|text| {
                ["price", "retry", "render", "a"]
                    .iter()
                    .map(|word| text.matches(word).count() as f32)
                    .collect()
            })
            .collect();
        Ok(Embeddings { vectors, tokens: 7 })
    }
}

struct Setup {
    meaning: Arc<Meaning>,
    model: Arc<Counting>,
    settings: Arc<SettingsService>,
    egress: Arc<Egress>,
    project: tempfile::TempDir,
    _cache: tempfile::TempDir,
}

fn setup() -> Setup {
    let platform = PluginId::parse(crate::i18n::PLATFORM).expect("id");
    let settings = Arc::new(SettingsService::new(&platform, None).expect("settings"));
    let store = Arc::new(Store::in_memory().expect("store"));
    let egress = Arc::new(Egress::new(Arc::clone(&settings), store).expect("egress"));
    let model = Arc::new(Counting::default());
    let ai = Ai::new(Arc::clone(&model) as Arc<dyn Backend>);
    ai.add(ProviderDef {
        id: "com.example.ai.p".into(),
        plugin: PluginId::parse("com.example.ai").expect("id"),
        title: "p".into(),
        implementation: "provider".into(),
        models: vec![],
        dynamic_models: true,
        hosts: vec![],
    });
    let meaning = Arc::new(Meaning::new(Arc::new(ai), Arc::clone(&egress)));
    let cache = tempfile::tempdir().expect("cache");
    meaning.set_dir(cache.path().join("meaning"));
    let project = tempfile::tempdir().expect("project");
    let write = |path: &str, text: &str| {
        let file = project.path().join(path);
        std::fs::create_dir_all(file.parent().expect("parent")).expect("dir");
        std::fs::write(file, text).expect("write");
    };
    write("src/orders.rs", "fn price(order) {\n  price * price\n}\n");
    write("src/net.rs", "fn retry() {\n  retry()\n}\n");
    write("secret/keys.rs", "fn price() { price price price }\n");
    write("deps.lock", "price price\n");
    write(".devforge/aiignore", "secret/\n");
    Setup {
        meaning,
        model,
        settings,
        egress,
        project,
        _cache: cache,
    }
}

fn choose(s: &Setup, model: &str) {
    s.settings
        .set(
            "ai.roles",
            json!({ "embedding": { "provider": "com.example.ai.p", "model": model } }),
        )
        .expect("chosen");
}

fn paths(s: &Setup, query: &str) -> Vec<String> {
    let token = CancellationToken::new();
    s.meaning
        .search(s.project.path(), query, 5, AGENT_TIME, &token, &|_, _| {})
        .expect("search")
        .expect("a model")
        .hits
        .into_iter()
        .map(|hit| hit.path)
        .collect()
}

fn sent(s: &Setup) -> Vec<String> {
    std::mem::take(&mut *s.model.seen.lock().expect("seen"))
}

#[test]
fn nothing_is_offered_or_sent_until_the_user_names_a_model() {
    let s = setup();
    let tool = SearchMeaning(Arc::clone(&s.meaning));
    assert!(!tool.available());
    let token = CancellationToken::new();
    let found = s
        .meaning
        .search(s.project.path(), "price", 5, AGENT_TIME, &token, &|_, _| {});
    assert_eq!(found.expect("search"), None);
    assert!(sent(&s).is_empty());
    choose(&s, "one");
    assert!(tool.available());
    s.settings
        .set("ai.enabled", json!(false))
        .expect("switched off");
    assert!(!tool.available());
}

#[test]
fn the_closest_code_comes_first_and_only_changes_are_sent_again() {
    let s = setup();
    choose(&s, "one");
    assert_eq!(paths(&s, "price"), ["src/orders.rs", "src/net.rs"]);
    let first = sent(&s);
    assert_eq!(first.len(), 3, "two files and the question: {first:?}");
    assert!(!first.iter().any(|text| text.contains("keys.rs")));

    assert_eq!(paths(&s, "retry")[0], "src/net.rs");
    assert_eq!(sent(&s), ["retry"], "nothing changed");

    std::fs::write(
        s.project.path().join("src/net.rs"),
        "fn render() { render(render) }\n",
    )
    .expect("write");
    assert_eq!(paths(&s, "render")[0], "src/net.rs");
    assert_eq!(sent(&s).len(), 2, "the changed file and the question");

    std::fs::remove_file(s.project.path().join("src/net.rs")).expect("remove");
    assert_eq!(paths(&s, "render"), ["src/orders.rs"]);
    sent(&s);

    // Another model's vectors do not compare with these.
    choose(&s, "two");
    assert_eq!(paths(&s, "price"), ["src/orders.rs"]);
    assert_eq!(sent(&s).len(), 2);
}

#[test]
fn a_moved_piece_is_not_sent_again() {
    let s = setup();
    choose(&s, "one");
    let file = s.project.path().join("src/long.rs");
    let part = |word: &str| format!("fn {word}() {{\n{}}}\n\n", format!("  {word}\n").repeat(40));
    std::fs::write(&file, part("price") + &part("retry")).expect("write");
    paths(&s, "price");
    sent(&s);
    std::fs::write(&file, part("price") + &part("render")).expect("write");
    paths(&s, "price");
    let again = sent(&s);
    assert_eq!(again.len(), 2, "one piece and the question: {again:?}");
    assert!(again[0].contains("render"));
}

#[test]
fn what_does_not_fit_the_time_is_left_for_the_next_call() {
    let s = setup();
    choose(&s, "one");
    for i in 0..450 {
        std::fs::write(
            s.project.path().join(format!("src/f{i}.rs")),
            format!("fn price_{i}() {{}}\n"),
        )
        .expect("write");
    }
    let token = CancellationToken::new();
    let ask = |time| {
        s.meaning
            .search(s.project.path(), "price", 3, time, &token, &|_, _| {})
            .expect("search")
            .expect("a model")
    };
    let found = ask(Duration::ZERO);
    assert_eq!((found.missing, found.files), (252, 452));
    assert_eq!(found.hits.len(), 3);
    assert_eq!(ask(AGENT_TIME).missing, 0);
}

#[test]
fn a_refusal_is_told_and_recorded_once() {
    let s = setup();
    choose(&s, "one");
    s.model.fails.store(true, Ordering::Relaxed);
    let token = CancellationToken::new();
    let error = s
        .meaning
        .search(s.project.path(), "price", 5, AGENT_TIME, &token, &|_, _| {})
        .expect_err("refused");
    assert_eq!(error.code(), "ai.unauthorized");
    s.model.fails.store(false, Ordering::Relaxed);
    assert_eq!(paths(&s, "price")[0], "src/orders.rs");
    let audit = s.egress.audit(10).expect("audit");
    let outcomes: Vec<(&str, &str, u64)> = audit
        .iter()
        .map(|entry| (entry.role.as_str(), entry.outcome.as_str(), entry.input))
        .collect();
    assert_eq!(
        outcomes,
        [
            ("embedding", "ok", 7),
            ("embedding", "ok", 7),
            ("embedding", "ai.unauthorized", 0)
        ]
    );
}

#[test]
fn the_agent_gets_places_and_code() {
    let s = setup();
    choose(&s, "one");
    let (ignore, token) = (Ignore::default(), CancellationToken::new());
    let told = Mutex::new(Vec::new());
    let cx = ToolCx {
        root: s.project.path(),
        ignore: &ignore,
        token: &token,
        open_text: &|_: &Path| None,
        tell: &|parts: &[Progress]| told.lock().expect("told").push(parts[0].title.clone()),
        sandbox: devforge_ai::Confinement::default(),
    };
    let tool = SearchMeaning(Arc::clone(&s.meaning));
    assert_eq!(tool.spec().def.name, TOOL);
    let answer = tool
        .run(&cx, &json!({ "query": "price", "limit": 1 }))
        .expect("answer");
    assert!(
        answer
            .text
            .starts_with("## src/orders.rs:1-3\n```\nfn price(order) {"),
        "{}",
        answer.text
    );
    assert_eq!(answer.files, ["src/orders.rs"]);
    assert_eq!(*told.lock().expect("told"), ["2 / 2"]);
}

#[test]
fn small_vectors_keep_their_direction() {
    let close = |a: &[f32], b: &[f32]| alike(&small(a), &small(b));
    assert!(close(&[0.01, 0.02], &[1.0, 2.0]).is_some_and(|score| score > 0.999));
    assert!(close(&[1.0, 0.0], &[-1.0, 0.0]).is_some_and(|score| score < -0.999));
    assert_eq!(close(&[1.0], &[1.0, 2.0]), None);
    assert_eq!(close(&[0.0], &[1.0]), None);
}
