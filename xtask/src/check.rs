//! `cargo xtask check`: the full gate every commit must pass.

use crate::{rules, shell};

struct Step {
    name: &'static str,
    run: fn() -> Result<(), String>,
}

pub fn run(args: &[String]) -> Result<(), String> {
    let rust_only = args.iter().any(|arg| arg == "--rust-only");
    let mut steps = vec![
        Step {
            name: "convention rules",
            run: convention_rules,
        },
        Step {
            name: "rustfmt",
            run: rustfmt,
        },
        Step {
            name: "clippy",
            run: clippy,
        },
        Step {
            name: "rust tests",
            run: rust_tests,
        },
        Step {
            name: "api parity",
            run: api_parity,
        },
        Step {
            name: "protocol bindings",
            run: protocol_bindings,
        },
        Step {
            name: "dependency policy",
            run: dependency_policy,
        },
    ];
    if !rust_only && frontend_present() {
        steps.push(Step {
            name: "frontend typecheck",
            run: frontend_typecheck,
        });
        steps.push(Step {
            name: "frontend build",
            run: frontend_build,
        });
    }

    for (index, step) in steps.iter().enumerate() {
        println!("\n==> [{}/{}] {}", index + 1, steps.len(), step.name);
        (step.run)().map_err(|err| format!("check step `{}` failed: {err}", step.name))?;
    }
    println!("\nall checks passed");
    Ok(())
}

fn convention_rules() -> Result<(), String> {
    rules::report(&rules::scan_repository()?)
}

fn api_parity() -> Result<(), String> {
    crate::parity::run(&[])
}

fn protocol_bindings() -> Result<(), String> {
    crate::codegen::run(&["--check".to_string()])
}

fn rustfmt() -> Result<(), String> {
    shell::run("cargo", &["fmt", "--all", "--check"])
}

fn clippy() -> Result<(), String> {
    shell::run(
        "cargo",
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ],
    )?;
    // What ships without windows has less code, and nothing else would notice.
    shell::run(
        "cargo",
        &[
            "clippy",
            "-p",
            "devforge-desktop",
            "--no-default-features",
            "--bin",
            "devforge-server",
            "--",
            "-D",
            "warnings",
        ],
    )
}

fn rust_tests() -> Result<(), String> {
    shell::run("cargo", &["test", "--workspace", "--quiet"])
}

/// License, advisory, ban and source policy from `deny.toml`. CI always runs it; locally it
/// is skipped with a notice when cargo-deny is not installed.
fn dependency_policy() -> Result<(), String> {
    if !shell::has_tool("cargo-deny", "--version") {
        println!("cargo-deny not installed; skipped (install: cargo install cargo-deny --locked)");
        return Ok(());
    }
    shell::run("cargo", &["deny", "--log-level", "error", "check"])
}

/// The frontend gate only runs once a pnpm workspace with packages exists.
fn frontend_present() -> bool {
    let root = shell::repo_root();
    root.join("pnpm-workspace.yaml").is_file() && root.join("node_modules").is_dir()
}

fn frontend_typecheck() -> Result<(), String> {
    shell::run("pnpm", &["-r", "--if-present", "typecheck"])
}

fn frontend_build() -> Result<(), String> {
    shell::run("pnpm", &["-r", "--if-present", "build"])
}
