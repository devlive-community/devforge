//! Small helpers for running external tools from xtask.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Absolute path of the repository root (the parent of the `xtask` crate).
pub fn repo_root() -> PathBuf {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest_dir
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| manifest_dir.to_path_buf())
}

/// Runs `program args...` in the repository root and fails when it exits non-zero.
pub fn run(program: &str, args: &[&str]) -> Result<(), String> {
    run_in(&repo_root(), program, args)
}

/// Runs `program args...` in `dir` and fails when it exits non-zero.
pub fn run_in(dir: &Path, program: &str, args: &[&str]) -> Result<(), String> {
    println!("$ {program} {}", args.join(" "));
    let status = Command::new(program)
        .args(args)
        .current_dir(dir)
        .status()
        .map_err(|err| format!("failed to start {program}: {err}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{program} {} exited with {status}", args.join(" ")))
    }
}

/// Returns true when `program probe_arg` runs successfully (used for optional tools).
pub fn has_tool(program: &str, probe_arg: &str) -> bool {
    Command::new(program)
        .arg(probe_arg)
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}
