//! `cargo xtask ai-eval [--case <name>] [--report <file.json>]`: runs the agent's evaluation
//! cases (`crates/app/devforge-desktop/evals/`) against their recorded model turns and prints
//! each case's result, turns and tokens. Fails when a case fails.

use std::path::PathBuf;
use std::process::Command;

use serde::Deserialize;

use crate::shell::repo_root;

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub case: String,
    pub passed: bool,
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
            if o.passed { "pass" } else { "FAIL" },
            o.turns,
            o.input_tokens,
            o.output_tokens
        ));
        for failure in &o.failures {
            out.push_str(&format!("{:<width$}    - {failure}\n", ""));
        }
    }
    let passed = outcomes.iter().filter(|o| o.passed).count();
    out.push_str(&format!(
        "{passed}/{} passed, {} turns, {} input and {} output tokens\n",
        outcomes.len(),
        outcomes.iter().map(|o| o.turns).sum::<usize>(),
        outcomes.iter().map(|o| o.input_tokens).sum::<u64>(),
        outcomes.iter().map(|o| o.output_tokens).sum::<u64>(),
    ));
    out
}

pub fn run(args: &[String]) -> Result<(), String> {
    let mut case = None;
    let mut report: Option<PathBuf> = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--case" => case = Some(rest.next().ok_or("--case needs a name")?.clone()),
            "--report" => report = Some(rest.next().ok_or("--report needs a file")?.into()),
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    let root = repo_root();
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
    let outcomes: Vec<Outcome> = std::fs::read_to_string(&file)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .ok_or_else(|| format!("the evaluation did not run ({status})"))?;
    print!("{}", table(&outcomes));
    if status.success() && outcomes.iter().all(|o| o.passed) {
        Ok(())
    } else {
        Err("some evaluation cases failed".into())
    }
}

#[cfg(test)]
#[path = "ai_eval_test.rs"]
mod tests;
