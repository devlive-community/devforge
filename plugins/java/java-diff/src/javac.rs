//! javac's answers: the exporter in `java/JavacExport.java`, run with the JDK's source
//! launcher over the same files.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::fact::{Fact, parse};

/// The exporter's source, written next to its output when it runs.
const EXPORTER: &str = include_str!("../java/JavacExport.java");

/// What javac said of the files.
#[derive(Debug, Default)]
pub struct JavacOutput {
    pub facts: Vec<Fact>,
    /// How many errors it reported.
    pub errors: usize,
    /// What it wrote besides the facts: the first errors.
    pub log: String,
}

/// Runs the exporter of the JDK at `home` over `files`, with `classpath` for the libraries.
pub fn javac_facts(
    home: &Path,
    files: &[PathBuf],
    classpath: &[PathBuf],
) -> Result<JavacOutput, String> {
    let work = tempfile::tempdir().map_err(|e| format!("no temporary folder: {e}"))?;
    let exporter = work.path().join("JavacExport.java");
    let list = work.path().join("files.txt");
    let out = work.path().join("javac.tsv");
    std::fs::write(&exporter, EXPORTER).map_err(|e| e.to_string())?;
    let listed: Vec<String> = files.iter().map(|f| f.display().to_string()).collect();
    std::fs::write(&list, listed.join("\n")).map_err(|e| e.to_string())?;
    let java = home
        .join("bin")
        .join(if cfg!(windows) { "java.exe" } else { "java" });
    let mut command = Command::new(&java);
    command
        .arg("--add-exports")
        .arg("jdk.compiler/com.sun.tools.javac.tree=ALL-UNNAMED")
        .arg(&exporter)
        .arg(&out);
    if !classpath.is_empty() {
        let joined = std::env::join_paths(classpath).map_err(|e| e.to_string())?;
        command.arg("-classpath").arg(joined);
    }
    command.arg("--").arg(format!("@{}", list.display()));
    let output = command
        .output()
        .map_err(|e| format!("cannot run {}: {e}", java.display()))?;
    let log = String::from_utf8_lossy(&output.stderr).into_owned();
    if !output.status.success() {
        return Err(format!("the exporter failed:\n{log}"));
    }
    let text = std::fs::read_to_string(&out).map_err(|e| e.to_string())?;
    let errors = log
        .lines()
        .find_map(|line| line.strip_prefix("javac errors: "))
        .and_then(|n| n.trim().parse().ok())
        .unwrap_or(0);
    Ok(JavacOutput {
        facts: parse(&text),
        errors,
        log,
    })
}
