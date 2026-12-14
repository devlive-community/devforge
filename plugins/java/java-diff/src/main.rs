//! `java-diff [--jdk <home>] [--classpath <jars>] [--limit <n>] [--min-agreement <percent>]
//! <file or folder>...`: compares javac's answers with DevForge's for Java sources and prints
//! the report. Fails when the agreement is under `--min-agreement`.

use std::path::PathBuf;
use std::process::ExitCode;

use devforge_java_diff::{Options, classes, run};

fn main() -> ExitCode {
    match main_inner() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::from(2)
        }
    }
}

fn main_inner() -> Result<bool, String> {
    let mut options = Options::default();
    let mut jdk = None;
    let mut limit = 50;
    let mut min_agreement = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or(format!("{name} needs a value"));
        match arg.as_str() {
            "--jdk" => jdk = Some(PathBuf::from(value("--jdk")?)),
            "--classpath" | "-cp" => {
                options
                    .classpath
                    .extend(std::env::split_paths(&value("--classpath")?));
            }
            "--limit" => {
                limit = value("--limit")?
                    .parse()
                    .map_err(|_| "--limit takes a number".to_string())?;
            }
            "--min-agreement" => {
                let percent: f64 = value("--min-agreement")?
                    .parse()
                    .map_err(|_| "--min-agreement takes a percentage".to_string())?;
                min_agreement = Some(percent / 100.0);
            }
            "-h" | "--help" => {
                println!(
                    "usage: java-diff [--jdk <home>] [--classpath <jars>] [--limit <n>] [--min-agreement <percent>] <file or folder>..."
                );
                return Ok(true);
            }
            _ => options.inputs.push(PathBuf::from(arg)),
        }
    }
    if options.inputs.is_empty() {
        return Err("give the Java files or folders to compare".to_string());
    }
    options.jdk = jdk
        .or_else(classes::default_jdk)
        .ok_or("no JDK found: give --jdk or set JAVA_HOME")?;
    let base = options
        .inputs
        .first()
        .and_then(|p| std::fs::canonicalize(p).ok())
        .map(|p| {
            if p.is_file() {
                p.parent().map(PathBuf::from).unwrap_or(p)
            } else {
                p
            }
        })
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let outcome = run(&options)?;
    if outcome.javac_errors > 0 {
        eprintln!(
            "javac reported {} errors; their files' answers are partial:\n{}",
            outcome.javac_errors, outcome.javac_log
        );
    }
    print!("{}", outcome.report.render(&outcome.texts, &base, limit));
    Ok(min_agreement.is_none_or(|min| outcome.report.agreement() >= min))
}
