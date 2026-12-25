//! `cargo xtask ai-eval [--case <name>] [--report <file.json>]`: runs the agent's evaluation
//! cases (`crates/app/devforge-desktop/evals/`) against their recorded model turns and prints
//! each case's result, turns and tokens. Fails when a case fails.
//!
//! `cargo xtask ai-eval --live <provider> <model> [--budget <tokens>] [--case <name>]` gives the
//! cases to a real model instead, which costs what the model costs: at most about `--budget`
//! tokens (500000 unless given). `DEVFORGE_EVAL_KEY` holds the key and `DEVFORGE_EVAL_URL` the
//! address for the providers `local` and `custom`. What the model did is kept in
//! `target/ai-eval/`. The plugins are taken from `target/bundled-plugins`.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

use crate::shell::repo_root;

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub case: String,
    pub passed: bool,
    /// Whether it could not be run here.
    #[serde(default)]
    pub skipped: bool,
    pub finish: String,
    pub turns: usize,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub failures: Vec<String>,
}

/// The table of `outcomes`, with a total line.
pub fn table(outcomes: &[Outcome]) -> String {
    let width = outcomes
        .iter()
        .map(|o| o.case.len())
        .max()
        .unwrap_or(4)
        .max(4);
    let mut out = format!(
        "{:<width$}  {:<6}  {:>5}  {:>9}  {:>9}\n",
        "case", "result", "turns", "input", "output"
    );
    for o in outcomes {
        out.push_str(&format!(
            "{:<width$}  {:<6}  {:>5}  {:>9}  {:>9}\n",
            o.case,
            match (o.passed, o.skipped) {
                (true, _) => "pass",
                (false, true) => "skip",
                (false, false) => "FAIL",
            },
            o.turns,
            o.input_tokens,
            o.output_tokens
        ));
        for failure in &o.failures {
            out.push_str(&format!("{:<width$}    - {failure}\n", ""));
        }
    }
    let passed = outcomes.iter().filter(|o| o.passed).count();
    let skipped = match outcomes.iter().filter(|o| o.skipped).count() {
        0 => String::new(),
        count => format!(", {count} skipped"),
    };
    out.push_str(&format!(
        "{passed}/{} passed{skipped}, {} turns, {} input and {} output tokens\n",
        outcomes.len(),
        outcomes.iter().map(|o| o.turns).sum::<usize>(),
        outcomes.iter().map(|o| o.input_tokens).sum::<u64>(),
        outcomes.iter().map(|o| o.output_tokens).sum::<u64>(),
    ));
    out
}

/// The tokens a live run may take unless told otherwise.
const BUDGET: u64 = 500_000;

fn run_live(
    root: &Path,
    provider: &str,
    model: &str,
    budget: u64,
    case: Option<&str>,
) -> Result<(), String> {
    let packages = root.join("target").join("bundled-plugins");
    if !packages.is_dir() {
        return Err("run cargo xtask bundle-plugins first".into());
    }
    let results = root.join("target").join("ai-eval");
    let _ = std::fs::remove_file(results.join("report.json"));
    println!("asking {model} of {provider}, up to about {budget} tokens");
    let status = Command::new("cargo")
        .args([
            "run",
            "-q",
            "-p",
            "devforge-desktop",
            "--features",
            "headless",
        ])
        .args(["--example", "ai_eval_live", "--"])
        .args([&packages, &results])
        .args([provider, model, &budget.to_string()])
        .args(case)
        .current_dir(root)
        .status()
        .map_err(|e| format!("failed to start cargo: {e}"))?;
    let outcomes = read_report(&results.join("report.json"))
        .ok_or_else(|| format!("the evaluation did not run ({status})"))?;
    print!("{}", table(&outcomes));
    println!("recorded in {}", results.display());
    // A real model may fail a case: that is the measurement, not an error of the run.
    if status.success() {
        Ok(())
    } else {
        Err("the evaluation ended early".into())
    }
}

fn read_report(file: &Path) -> Option<Vec<Outcome>> {
    serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()
}

pub fn run(args: &[String]) -> Result<(), String> {
    let mut case = None;
    let mut report: Option<PathBuf> = None;
    let mut live = None;
    let mut budget = BUDGET;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--case" => case = Some(rest.next().ok_or("--case needs a name")?.clone()),
            "--report" => report = Some(rest.next().ok_or("--report needs a file")?.into()),
            "--live" => {
                let mut next = || {
                    rest.next()
                        .cloned()
                        .ok_or("--live needs a provider and a model")
                };
                live = Some((next()?, next()?));
            }
            "--budget" => {
                budget = rest
                    .next()
                    .and_then(|n| n.parse().ok())
                    .ok_or("--budget needs a number of tokens")?;
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    let root = repo_root();
    if let Some((provider, model)) = live {
        return run_live(&root, &provider, &model, budget, case.as_deref());
    }
    let file = report
        .clone()
        .unwrap_or_else(|| root.join("target").join("ai-eval.json"));
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let _ = std::fs::remove_file(&file);
    let mut command = Command::new("cargo");
    command
        .args([
            "test",
            "-q",
            "-p",
            "devforge-desktop",
            "--lib",
            "--",
            "--exact",
            "ai_eval::tests::every_case_passes",
        ])
        .current_dir(&root)
        .env("DEVFORGE_AI_EVAL_REPORT", &file);
    if let Some(case) = &case {
        command.env("DEVFORGE_AI_EVAL_CASE", case);
    }
    let status = command
        .status()
        .map_err(|e| format!("failed to start cargo: {e}"))?;
    // The report is written before the test asserts, so it is there for failures too.
    let outcomes =
        read_report(&file).ok_or_else(|| format!("the evaluation did not run ({status})"))?;
    print!("{}", table(&outcomes));
    if status.success() && outcomes.iter().all(|o| o.passed || o.skipped) {
        Ok(())
    } else {
        Err("some evaluation cases failed".into())
    }
}

#[cfg(test)]
#[path = "ai_eval_test.rs"]
mod tests;
