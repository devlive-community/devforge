//! `cargo xtask diff-javac [options] <file or folder>...`: compares DevForge's answers about
//! Java sources with javac's, built in release and run from where it is invoked (so relative
//! paths are the caller's). Options are those of `java-diff --help`.

use std::process::Command;

use crate::shell;

pub fn run(args: &[String]) -> Result<(), String> {
    let manifest = shell::repo_root().join("Cargo.toml");
    let status = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
        .arg("run")
        .arg("--quiet")
        .arg("--release")
        .arg("--manifest-path")
        .arg(&manifest)
        .args(["-p", "devforge-java-diff", "--bin", "java-diff", "--"])
        .args(args)
        .status()
        .map_err(|e| format!("failed to start cargo: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("java-diff exited with {status}"))
    }
}
