//! `cargo xtask shadow-report [options]`: sums up the comparisons shadow mode kept (by
//! capability, how often the providers differ and how, the most common first).
//!
//! The records are read from the desktop's data folder (`<data>/devforge/shadow`) unless
//! `--dir` names another. `--max-rate <percent>` fails when more than that share differs.

use std::path::PathBuf;

use devforge_shadow::{Report, read_dir};

#[derive(Debug, PartialEq)]
pub struct Options {
    pub dir: Option<PathBuf>,
    pub top: usize,
    pub width: usize,
    pub max_rate: Option<f64>,
}

pub fn parse(args: &[String]) -> Result<Options, String> {
    let mut options = Options {
        dir: None,
        top: 10,
        width: 120,
        max_rate: None,
    };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = |name: &str| {
            args.next()
                .cloned()
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match arg.as_str() {
            "--dir" => options.dir = Some(PathBuf::from(value("--dir")?)),
            "--top" => options.top = number(&value("--top")?, "--top")?,
            "--width" => options.width = number(&value("--width")?, "--width")?,
            "--max-rate" => {
                let rate: f64 = value("--max-rate")?
                    .parse()
                    .map_err(|_| "--max-rate needs a percentage".to_string())?;
                if !(0.0..=100.0).contains(&rate) {
                    return Err("--max-rate needs a percentage from 0 to 100".into());
                }
                options.max_rate = Some(rate);
            }
            other => return Err(format!("unknown option: {other}")),
        }
    }
    Ok(options)
}

fn number(text: &str, name: &str) -> Result<usize, String> {
    text.parse()
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| format!("{name} needs a positive number"))
}

/// Where the desktop keeps its data: the platform's data folder, as Tauri finds it.
fn data_dir() -> Option<PathBuf> {
    let var = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if cfg!(windows) {
        var("APPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|home| home.join("Library").join("Application Support"))
    } else {
        var("XDG_DATA_HOME").or_else(|| var("HOME").map(|home| home.join(".local").join("share")))
    }
}

/// Whether `differ` of `compared` stays within `max_rate` percent.
pub fn within(compared: usize, differ: usize, max_rate: f64) -> bool {
    #[allow(clippy::cast_precision_loss)]
    let rate = if compared == 0 {
        0.0
    } else {
        differ as f64 / compared as f64 * 100.0
    };
    rate <= max_rate
}

pub fn run(args: &[String]) -> Result<(), String> {
    let options = parse(args)?;
    let dir = match options.dir {
        Some(dir) => dir,
        None => data_dir()
            .ok_or("no data folder; name one with --dir")?
            .join("devforge")
            .join("shadow"),
    };
    let (records, unreadable) =
        read_dir(&dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
    println!("shadow records in {}", dir.display());
    if unreadable > 0 {
        println!("{unreadable} line(s) were not records and were skipped");
    }
    let report = Report::new(&records);
    print!("{}", report.render(options.top, options.width));
    if let Some(max_rate) = options.max_rate {
        let (compared, differ) = report.totals();
        if !within(compared, differ, max_rate) {
            return Err(format!(
                "{differ} of {compared} comparisons differ, more than {max_rate}%"
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "shadow_report_test.rs"]
mod tests;
