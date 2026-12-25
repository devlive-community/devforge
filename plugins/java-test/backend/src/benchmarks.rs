//! JMH benchmarks: the `jmh` run configuration type (implementation `benchmarks`) runs JMH's
//! own main class from the project's libraries, and its results, which JMH writes as JSON, are
//! kept in the plugin's data folder, a file a run. The Benchmarks window shows a run's results
//! beside those of the last run before it that measured the same.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use devforge_base::{Error, Result};
use serde_json::{Value, json};

use crate::launch::Options;
use crate::model;

/// The implementation the type names.
pub const IMPLEMENTATION: &str = "benchmarks";
/// JMH's main class.
pub const MAIN: &str = "org.openjdk.jmh.Main";
/// Where JMH's annotation processor lists the benchmarks it made.
const LIST: &str = "META-INF/BenchmarkList";
/// How many runs of a project are kept.
const KEPT: usize = 50;

/// Whether JMH and the benchmarks it runs are on `classpath`.
pub fn check(classpath: &[PathBuf]) -> Result<()> {
    if !classpath
        .iter()
        .any(|path| model::jar_version(path, "jmh-core").is_some())
    {
        return Err(Error::new("java-test.no-jmh"));
    }
    if !classpath.iter().any(|path| path.join(LIST).is_file()) {
        return Err(Error::new("java-test.benchmarks-not-generated"));
    }
    Ok(())
}

/// JMH's arguments: what to run, how long, and where the results go. JMH names a benchmark
/// `a.B.Inner.method`.
pub fn arguments(options: &Options, result: &Path, debug: bool) -> Vec<String> {
    let class = options.class_name.trim().replace('$', ".");
    let method = options.method_name.trim();
    let quoted = class.replace('.', "\\.");
    let which = if method.is_empty() {
        format!("^{quoted}\\.[^.]+$")
    } else {
        format!("^{quoted}\\.{method}$")
    };
    let mut args = vec![which];
    if options.quick {
        args.extend(["-f", "1", "-wi", "3", "-w", "1s", "-i", "3", "-r", "1s"].map(String::from));
    }
    let own = options.jmh_arguments.iter().map(|arg| arg.trim());
    args.extend(own.filter(|arg| !arg.is_empty()).map(String::from));
    if debug {
        // A fork would run beside the JVM that is debugged.
        args.extend(["-f", "0"].map(String::from));
    }
    args.extend(["-rf", "json", "-rff"].map(String::from));
    args.push(result.display().to_string());
    args
}

/// A name for the folder of `project`'s results that stays the same.
fn name_of(project: &Path) -> String {
    let hash = project
        .to_string_lossy()
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    format!("{hash:016x}")
}

/// Where the results of `project` are, below the plugin's data folder.
pub fn folder(data: Option<&Path>, project: &Path) -> Result<PathBuf> {
    let data = data.ok_or_else(|| {
        Error::new("java-test.benchmarks-folder")
            .with("path", "?")
            .with("reason", "DEVFORGE_PLUGIN_DATA")
    })?;
    Ok(data.join("benchmarks").join(name_of(project)))
}

/// The runs in `folder`, the newest first: when each started, in milliseconds since 1970.
fn runs(folder: &Path) -> Vec<u64> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut runs: Vec<u64> = entries
        .filter_map(|entry| {
            let name = entry.file_name();
            name.to_str()?.strip_suffix(".json")?.parse().ok()
        })
        .collect();
    runs.sort_unstable_by(|a, b| b.cmp(a));
    runs
}

fn file(folder: &Path, run: u64) -> PathBuf {
    folder.join(format!("{run}.json"))
}

/// The file for the results of a run that starts now; the oldest runs go.
pub fn next_file(folder: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(folder).map_err(|error| {
        Error::new("java-test.benchmarks-folder")
            .with("path", folder.display().to_string())
            .with("reason", error.to_string())
    })?;
    for old in runs(folder).into_iter().skip(KEPT - 1) {
        // One that stays is tried again next time.
        let _ = std::fs::remove_file(file(folder, old));
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |passed| passed.as_millis());
    Ok(file(folder, u64::try_from(now).unwrap_or(u64::MAX)))
}

/// What run `run` measured; nothing while it goes on, or when it was stopped.
fn read(folder: &Path, run: u64) -> Vec<Value> {
    std::fs::read(file(folder, run))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// What makes two measurements ones of the same.
fn key(result: &Value) -> [&Value; 5] {
    [
        &result["benchmark"],
        &result["mode"],
        &result["params"],
        &result["threads"],
        &result["primaryMetric"]["scoreUnit"],
    ]
}

/// A score and its error; JMH writes `"NaN"` for an error it cannot tell.
fn measured(result: &Value) -> Option<(f64, Option<f64>)> {
    let metric = &result["primaryMetric"];
    Some((metric["score"].as_f64()?, metric["scoreError"].as_f64()))
}

/// The change from `before` to `now`: by how much of a hundred, and `better`, `worse` or
/// `within` the errors (`unknown` when an error is).
fn change(
    mode: &str,
    now: (f64, Option<f64>),
    before: (f64, Option<f64>),
) -> Option<(f64, &'static str)> {
    if before.0 == 0.0 {
        return None;
    }
    let percent = (now.0 - before.0) / before.0 * 100.0;
    let verdict = match (now.1, before.1) {
        (Some(a), Some(b)) if (now.0 - before.0).abs() <= a + b => "within",
        (Some(_), Some(_)) => {
            // Operations a time are the more the better, time an operation the less.
            let more = percent > 0.0;
            if more == (mode == "thrpt") {
                "better"
            } else {
                "worse"
            }
        }
        _ => "unknown",
    };
    Some((percent, verdict))
}

/// What the window shows of `folder`: its runs, and the results of `chosen`, or of the newest
/// run, each with the time before.
pub fn view(folder: &Path, chosen: Option<&str>) -> Result<Value> {
    let all: Vec<(u64, Vec<Value>)> = runs(folder)
        .into_iter()
        .map(|run| (run, read(folder, run)))
        .filter(|(_, results)| !results.is_empty())
        .collect();
    let at = chosen
        .and_then(|chosen| chosen.parse().ok())
        .and_then(|chosen: u64| all.iter().position(|(run, _)| *run == chosen))
        .unwrap_or(0);
    let listed: Vec<Value> = all
        .iter()
        .map(|(run, results)| {
            json!({ "id": run.to_string(), "at": run, "jdk": results[0]["jdkVersion"] })
        })
        .collect();
    let earlier = all.get(at + 1..).unwrap_or_default();
    let rows: Vec<Value> = all
        .get(at)
        .into_iter()
        .flat_map(|(_, results)| results)
        .filter_map(|result| {
            let now = measured(result)?;
            let before = earlier
                .iter()
                .flat_map(|(_, results)| results)
                .find(|other| key(other) == key(result));
            let mode = result["mode"].as_str().unwrap_or_default();
            let told = before.and_then(|before| {
                let (score, error) = measured(before)?;
                let change = change(mode, now, (score, error));
                Some(json!({
                    "score": score,
                    "error": error,
                    "jdk": before["jdkVersion"],
                    "percent": change.map(|(percent, _)| percent),
                    "verdict": change.map(|(_, verdict)| verdict),
                }))
            });
            Some(json!({
                "benchmark": result["benchmark"],
                "mode": mode,
                "params": result["params"],
                "threads": result["threads"],
                "unit": result["primaryMetric"]["scoreUnit"],
                "score": now.0,
                "error": now.1,
                "jdk": result["jdkVersion"],
                "before": told,
            }))
        })
        .collect();
    Ok(json!({
        "runs": listed,
        "run": all.get(at).map(|(run, _)| run.to_string()),
        "rows": rows,
    }))
}

/// Where the benchmark `name` (`a.B.Inner.method`) is written.
pub fn locate(model: &Value, name: &str) -> Option<(PathBuf, Option<usize>)> {
    let (class, method) = name.rsplit_once('.')?;
    let mut class = class.to_string();
    loop {
        let found = model::locate(model, &json!({ "class": class, "method": method }));
        if found.is_some() {
            return found;
        }
        // The last class may be inside the one before.
        let at = class.rfind('.')?;
        class.replace_range(at..=at, "$");
    }
}

#[cfg(test)]
#[path = "benchmarks_test.rs"]
mod tests;
