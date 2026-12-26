//! Repository automation for DevForge. Run with `cargo xtask <command>`.

mod ai_eval;
mod bench;
mod bundle;
mod check;
mod codegen;
mod diff_javac;
mod parity;
mod plugin_repo;
mod release_repo;
mod rules;
mod server_package;
mod shadow_report;
mod shell;
mod syntax_gen;
mod ungrammar;

use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let command = args.next();
    let rest: Vec<String> = args.collect();
    let result = match command.as_deref() {
        None | Some("help" | "-h" | "--help") => {
            print_usage();
            Ok(())
        }
        Some("ai-eval") => ai_eval::run(&rest),
        Some("bench") => bench::run(&rest),
        Some("bundle-plugins") => bundle::run_command(&rest),
        Some("check") => check::run(&rest),
        Some("api-parity") => parity::run(&rest),
        Some("codegen") => codegen::run(&rest),
        Some("diff-javac") => diff_javac::run(&rest),
        Some("plugin-repo") => plugin_repo::run(&rest),
        Some("release-repo") => release_repo::run(&rest),
        Some("rules") => rules::run(&rest),
        Some("server-package") => server_package::run_command(&rest),
        Some("shadow-report") => shadow_report::run(&rest),
        Some(other) => Err(format!("unknown command: {other}")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

fn print_usage() {
    println!("usage: cargo xtask <command>");
    println!();
    println!("commands:");
    println!(
        "  ai-eval [--case <name>] [--report <file.json>]  run the agent's evaluation cases on their recordings"
    );
    println!(
        "  ai-eval --live <provider> <model> [--budget <tokens>] [--case <name>]  the same with a real model, at its cost"
    );
    println!(
        "  bench [--quick] [--baseline <results.json>] [--fail-on-regression]  run the editor benchmarks against perf-budgets.toml"
    );
    println!(
        "  bundle-plugins [--release] [--from <repository>] [--base | --all]  assemble the shipped plugins' packages"
    );
    println!("  check [--rust-only]   run every pre-commit check in order");
    println!("  api-parity            check that the WIT and Rust plugin APIs are paired");
    println!(
        "  plugin-repo keygen <folder> | init <dir> --keys <folder> | publish <dir> --from <bundles>... [--source <repository>]... --texts <language pack> --catalog <file> --commit <hash> --generation <n> [--days <n>]  maintain the plugin repository of the marketplace"
    );
    println!(
        "  release-repo keygen | init <dir> | publish <dir> [--version <v> --channel <c> [--notes <locale>=<file>]... <os>-<arch>=<format>:<file>...] [--days <n>]  maintain the application release repository"
    );
    println!("  rules [--file <path>]   run the convention scanner (or scan the given files)");
    println!(
        "  codegen [--check]     generate protocol bindings and typed syntax (or verify they are current)"
    );
    println!(
        "  diff-javac [--jdk <home>] [--classpath <jars>] [--min-agreement <percent>] <file or folder>...  compare DevForge's Java semantics with javac"
    );
    println!(
        "  server-package [--debug] <folder>  pack devforge-server for projects on other computers"
    );
    println!(
        "  shadow-report [--dir <folder>] [--top <n>] [--width <n>] [--max-rate <percent>]  sum up what shadow mode compared"
    );
    println!("  help                  show this message");
}
