//! Gives the agent's evaluation cases to a real model; `cargo xtask ai-eval --live` runs it:
//!
//! `ai_eval_live <plugin packages> <results> <provider> <model> <budget> [<case>]`
//!
//! `DEVFORGE_EVAL_KEY` is the key of the service, kept in memory only, and `DEVFORGE_EVAL_URL`
//! the address of the providers `local` and `custom`. Each case works on a copy of its project in
//! a folder that is deleted afterwards. The results are `report.json` and a recording per case.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use devforge_ai::Route;
use devforge_base::{Error, Result};
use devforge_desktop::ai_eval::{cases, reread, run_live};
use devforge_desktop::headless::Headless;
use serde_json::json;

fn failed(reason: impl std::fmt::Display) -> Error {
    Error::new("eval.io").with("reason", reason.to_string())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [packages, results, provider, model, budget, only @ ..] = args.as_slice() else {
        eprintln!("ai_eval_live <plugin packages> <results> <provider> <model> <budget> [<case>]");
        std::process::exit(2);
    };
    let budget: u64 = budget.parse().map_err(failed)?;
    let home = tempfile::tempdir().map_err(failed)?;
    let mut settings = json!({ "appearance.language": "en" });
    if let Ok(url) = std::env::var("DEVFORGE_EVAL_URL") {
        for key in ["localUrl", "customUrl"] {
            settings[format!("ai-openai-compatible.{key}")] = json!(url);
        }
    }
    let (host, _) = Headless::start(home.path(), &[PathBuf::from(packages)], &settings)?;
    let core = host.core();
    let found = core.ai().providers().into_iter().find(|known| {
        known.id == *provider || known.id.rsplit('.').next() == Some(provider.as_str())
    });
    let Some(found) = found else {
        let known: Vec<String> = core.ai().providers().into_iter().map(|p| p.id).collect();
        return Err(failed(format!(
            "no provider {provider}; there are {known:?}"
        )));
    };
    if let Ok(key) = std::env::var("DEVFORGE_EVAL_KEY") {
        let window = host.window("eval", home.path(), |_, _| {})?;
        let host = match found.hosts.first() {
            Some(host) => host.clone(),
            None => std::env::var("DEVFORGE_EVAL_URL")
                .ok()
                .and_then(|url| devforge_plugin_manifest::url_host(&url))
                .ok_or_else(|| failed("DEVFORGE_EVAL_URL is not set"))?,
        };
        window.request(
            "accounts/call",
            json!({
                "provider": found.id,
                "method": "tokenSignIn",
                "params": { "host": host, "token": key },
            }),
        )?;
    }
    let route = Route {
        provider: found.id,
        model: model.clone(),
        effort: None,
    };
    let left = Arc::new(AtomicU64::new(budget));
    let results = Path::new(results);
    std::fs::create_dir_all(results).map_err(failed)?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("evals");
    let mut outcomes = Vec::new();
    for case in cases(&root) {
        if only.first().is_some_and(|name| !case.ends_with(name)) {
            continue;
        }
        let work = tempfile::tempdir().map_err(failed)?;
        let began = std::time::Instant::now();
        let (outcome, recording) = run_live(&case, work.path(), core.ai(), &route, &left)?;
        let together = recording.turns.iter().map(|turn| turn.calls.len()).max();
        eprintln!(
            "{}: {} in {} s, {} turns, up to {} calls in one, {} files read again",
            outcome.case,
            if outcome.passed { "pass" } else { "FAIL" },
            began.elapsed().as_secs(),
            outcome.turns,
            together.unwrap_or_default(),
            reread(&recording.turns).len(),
        );
        let write = |file: String, text: serde_json::Result<String>| {
            std::fs::write(results.join(file), text.map_err(failed)?).map_err(failed)
        };
        write(
            format!("{}.replay.json", outcome.case),
            serde_json::to_string_pretty(&recording),
        )?;
        outcomes.push(outcome);
        write(
            "report.json".into(),
            serde_json::to_string_pretty(&outcomes),
        )?;
    }
    Ok(())
}
