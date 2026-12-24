//! `cargo xtask bench`: runs the editor benchmarks and checks them against
//! `perf-budgets.toml`.
//!
//! The Rust benches are criterion benches (`target/criterion/<id>/new/`); the page's benches
//! run in Node and write their results as JSON. The same command runs on every platform; CI
//! runs it nightly on each and keeps the last results as the baseline for the next run.
//!
//! Results and a report go to `target/bench/`: `results.json` (to pass as the next run's
//! `--baseline`) and `report.md` (also appended to the GitHub job summary when there is one).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::shell;

/// Rust benches: (package, bench target).
const RUST_BENCHES: &[(&str, &str)] =
    &[("devforge-text", "editing"), ("devforge-core", "documents")];

/// The page's benches, run in this package's folder.
const WEB_PACKAGE: &str = "frontend/editor";
const WEB_BENCH: &str = "bench/editor.bench.ts";

/// The grammar the page's highlighting benches use, found by scope among the plugins'.
const BENCH_GRAMMAR_SCOPE: &str = "source.java";

/// Over this much slower than the baseline is reported.
pub const WARN_REGRESSION: f64 = 0.05;
/// Over this much slower than the baseline is a regression.
pub const FAIL_REGRESSION: f64 = 0.10;

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Budget {
    pub id: String,
    pub mean_us: f64,
    #[serde(default)]
    pub p95_us: Option<f64>,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Deserialize)]
struct BudgetFile {
    #[serde(default)]
    budget: Vec<Budget>,
}

/// One benchmark's timing, in nanoseconds per operation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Measured {
    pub mean_ns: f64,
    pub p95_ns: f64,
}

/// Results by benchmark id.
pub type Results = BTreeMap<String, Measured>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Ok,
    /// Within budget, but slower than the baseline by more than [`WARN_REGRESSION`].
    Slower,
    /// Slower than the baseline by more than [`FAIL_REGRESSION`].
    Regressed,
    OverBudget,
    Missing,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub budget: Budget,
    pub measured: Option<Measured>,
    /// Change of the mean against the baseline (0.1 = 10 % slower).
    pub change: Option<f64>,
    pub status: Status,
}

pub fn parse_budgets(text: &str) -> Result<Vec<Budget>, String> {
    let file: BudgetFile =
        toml::from_str(text).map_err(|err| format!("perf-budgets.toml is invalid: {err}"))?;
    let mut seen = std::collections::BTreeSet::new();
    for budget in &file.budget {
        if !seen.insert(budget.id.as_str()) {
            return Err(format!("perf-budgets.toml lists {} twice", budget.id));
        }
    }
    Ok(file.budget)
}

/// A criterion benchmark's timing from its `estimates.json` and `sample.json`.
pub fn criterion_result(estimates: &str, sample: &str) -> Result<Measured, String> {
    #[derive(Deserialize)]
    struct Estimate {
        point_estimate: f64,
    }
    #[derive(Deserialize)]
    struct Estimates {
        mean: Estimate,
    }
    #[derive(Deserialize)]
    struct Sample {
        iters: Vec<f64>,
        times: Vec<f64>,
    }
    let estimates: Estimates =
        serde_json::from_str(estimates).map_err(|err| format!("estimates.json: {err}"))?;
    let sample: Sample =
        serde_json::from_str(sample).map_err(|err| format!("sample.json: {err}"))?;
    let mut per_iteration: Vec<f64> = sample
        .times
        .iter()
        .zip(&sample.iters)
        .filter(|(_, iters)| **iters > 0.0)
        .map(|(time, iters)| time / iters)
        .collect();
    per_iteration.sort_by(f64::total_cmp);
    let mean_ns = estimates.mean.point_estimate;
    Ok(Measured {
        mean_ns,
        p95_ns: percentile(&per_iteration, 0.95).unwrap_or(mean_ns),
    })
}

/// The `fraction` percentile of sorted `values`.
fn percentile(values: &[f64], fraction: f64) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    let index = ((values.len() as f64) * fraction) as usize;
    values.get(index.min(values.len() - 1)).copied()
}

/// The page benches' results file.
pub fn web_results(text: &str) -> Result<Results, String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Entry {
        id: String,
        mean_ns: f64,
        p95_ns: f64,
    }
    #[derive(Deserialize)]
    struct File {
        benchmarks: Vec<Entry>,
    }
    let file: File =
        serde_json::from_str(text).map_err(|err| format!("web bench results: {err}"))?;
    Ok(file
        .benchmarks
        .into_iter()
        .map(|entry| {
            (
                entry.id,
                Measured {
                    mean_ns: entry.mean_ns,
                    p95_ns: entry.p95_ns,
                },
            )
        })
        .collect())
}

/// Each budget against what was measured and the baseline.
pub fn evaluate(budgets: &[Budget], results: &Results, baseline: Option<&Results>) -> Vec<Row> {
    budgets
        .iter()
        .map(|budget| {
            let measured = results.get(&budget.id).copied();
            let change = measured.and_then(|now| {
                let before = baseline?.get(&budget.id)?;
                (before.mean_ns > 0.0).then_some(now.mean_ns / before.mean_ns - 1.0)
            });
            let status = match measured {
                None => Status::Missing,
                Some(m)
                    if m.mean_ns > budget.mean_us * 1e3
                        || budget.p95_us.is_some_and(|p95| m.p95_ns > p95 * 1e3) =>
                {
                    Status::OverBudget
                }
                Some(_) => match change {
                    Some(change) if change > FAIL_REGRESSION => Status::Regressed,
                    Some(change) if change > WARN_REGRESSION => Status::Slower,
                    _ => Status::Ok,
                },
            };
            Row {
                budget: budget.clone(),
                measured,
                change,
                status,
            }
        })
        .collect()
}

pub fn format_ns(ns: f64) -> String {
    if ns >= 1e6 {
        format!("{:.2} ms", ns / 1e6)
    } else if ns >= 1e3 {
        format!("{:.2} µs", ns / 1e3)
    } else {
        format!("{ns:.1} ns")
    }
}

/// The rows as a Markdown table, for the job summary.
pub fn report(rows: &[Row], platform: &str) -> String {
    let mut out = format!(
        "## Editor benchmarks ({platform})\n\n\
         | Benchmark | Mean | p95 | Budget | vs. baseline | Status |\n\
         |---|---:|---:|---:|---:|---|\n"
    );
    for row in rows {
        let (mean, p95) = row.measured.map_or(("—".into(), "—".into()), |m| {
            (format_ns(m.mean_ns), format_ns(m.p95_ns))
        });
        let budget = match row.budget.p95_us {
            Some(p95) => format!(
                "{} (p95 {})",
                format_ns(row.budget.mean_us * 1e3),
                format_ns(p95 * 1e3)
            ),
            None => format_ns(row.budget.mean_us * 1e3),
        };
        let change = row
            .change
            .map_or_else(|| "—".to_string(), |c| format!("{:+.1} %", c * 100.0));
        let status = match row.status {
            Status::Ok => "ok",
            Status::Slower => "slower",
            Status::Regressed => "**regressed**",
            Status::OverBudget => "**over budget**",
            Status::Missing => "**missing**",
        };
        let _ = writeln!(
            out,
            "| `{}` | {mean} | {p95} | {budget} | {change} | {status} |",
            row.budget.id
        );
    }
    out
}

pub fn run(args: &[String]) -> Result<(), String> {
    let mut quick = false;
    let mut fail_on_regression = false;
    let mut baseline: Option<PathBuf> = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--quick" => quick = true,
            "--fail-on-regression" => fail_on_regression = true,
            "--baseline" => {
                baseline = Some(PathBuf::from(
                    rest.next().ok_or("--baseline needs a results file")?,
                ));
            }
            other => return Err(format!("unknown bench option: {other}")),
        }
    }
    let root = shell::repo_root();
    let budgets = parse_budgets(
        &std::fs::read_to_string(root.join("perf-budgets.toml"))
            .map_err(|err| format!("perf-budgets.toml: {err}"))?,
    )?;
    let target =
        std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from);
    let out = target.join("bench");
    std::fs::create_dir_all(&out).map_err(|err| format!("{}: {err}", out.display()))?;

    let mut results = Results::new();
    for (package, bench) in RUST_BENCHES {
        let mut command = vec!["bench", "-p", package, "--bench", bench, "--"];
        if quick {
            command.extend(["--warm-up-time", "1", "--measurement-time", "2"]);
        }
        shell::run("cargo", &command)?;
    }
    for budget in &budgets {
        if let Some(measured) = read_criterion(&target.join("criterion"), &budget.id)? {
            results.insert(budget.id.clone(), measured);
        }
    }

    let web_out = out.join("editor-web.json");
    let web_out_arg = web_out.to_string_lossy().into_owned();
    let mut command = vec![WEB_BENCH.to_string(), "--out".into(), web_out_arg];
    match find_grammar(&root.join("plugins"), BENCH_GRAMMAR_SCOPE) {
        Some(grammar) => {
            command.extend(["--grammar".into(), grammar.to_string_lossy().into_owned()]);
        }
        None => {
            println!("no {BENCH_GRAMMAR_SCOPE} grammar among the plugins; skipping highlighting")
        }
    }
    if quick {
        command.push("--quick".into());
    }
    run_in(&root.join(WEB_PACKAGE), "node", &command)?;
    let web =
        std::fs::read_to_string(&web_out).map_err(|err| format!("{}: {err}", web_out.display()))?;
    results.extend(web_results(&web)?);

    let baseline = match &baseline {
        Some(path) if path.is_file() => {
            let text = std::fs::read_to_string(path)
                .map_err(|err| format!("{}: {err}", path.display()))?;
            Some(serde_json::from_str::<Results>(&text).map_err(|err| format!("baseline: {err}"))?)
        }
        Some(path) => {
            println!(
                "no baseline at {}; comparing with budgets only",
                path.display()
            );
            None
        }
        None => None,
    };
    let rows = evaluate(&budgets, &results, baseline.as_ref());
    let platform = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    let markdown = report(&rows, &platform);
    println!("\n{markdown}");
    write(
        &out.join("results.json"),
        &serde_json::to_string_pretty(&results).map_err(|err| err.to_string())?,
    )?;
    write(&out.join("report.md"), &markdown)?;
    if let Some(summary) = std::env::var_os("GITHUB_STEP_SUMMARY") {
        let previous = std::fs::read_to_string(&summary).unwrap_or_default();
        write(Path::new(&summary), &format!("{previous}{markdown}\n"))?;
    }

    let failed: Vec<&str> = rows
        .iter()
        .filter(|row| match row.status {
            Status::OverBudget | Status::Missing => true,
            Status::Regressed => fail_on_regression,
            Status::Ok | Status::Slower => false,
        })
        .map(|row| row.budget.id.as_str())
        .collect();
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!("benchmarks failed: {}", failed.join(", ")))
    }
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|err| format!("{}: {err}", path.display()))
}

fn read_criterion(dir: &Path, id: &str) -> Result<Option<Measured>, String> {
    let new = dir.join(id).join("new");
    let (estimates, sample) = (new.join("estimates.json"), new.join("sample.json"));
    if !estimates.is_file() || !sample.is_file() {
        return Ok(None);
    }
    let read = |path: &Path| {
        std::fs::read_to_string(path).map_err(|err| format!("{}: {err}", path.display()))
    };
    criterion_result(&read(&estimates)?, &read(&sample)?).map(Some)
}

/// A TextMate grammar with `scope` among the plugins' `grammars/` folders.
fn find_grammar(plugins: &Path, scope: &str) -> Option<PathBuf> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Head {
        scope_name: String,
    }
    let mut candidates: Vec<PathBuf> = std::fs::read_dir(plugins)
        .ok()?
        .flatten()
        .filter_map(|plugin| std::fs::read_dir(plugin.path().join("grammars")).ok())
        .flat_map(|files| files.flatten().map(|file| file.path()))
        .filter(|path| path.to_string_lossy().ends_with(".tmLanguage.json"))
        .collect();
    candidates.sort();
    candidates.into_iter().find(|path| {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str::<Head>(&text).ok())
            .is_some_and(|head| head.scope_name == scope)
    })
}

fn run_in(dir: &Path, program: &str, args: &[String]) -> Result<(), String> {
    println!("$ (cd {}) {program} {}", dir.display(), args.join(" "));
    let status = std::process::Command::new(program)
        .args(args)
        .current_dir(dir)
        .status()
        .map_err(|err| format!("failed to start {program}: {err}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{program} exited with {status}"))
    }
}

#[cfg(test)]
#[path = "bench_test.rs"]
mod tests;
