//! `devforge-cli`: the headless entry point to the DevForge core.

mod version;

use std::process::ExitCode;

use clap::{Parser, Subcommand};
use devforge_log::LogConfig;

#[derive(Debug, Parser)]
#[command(
    name = "devforge-cli",
    version,
    about = "Headless DevForge command line"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Print version and build information.
    Version {
        /// Print machine-readable JSON.
        #[arg(long)]
        json: bool,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let config = LogConfig {
        filter: "warn".into(),
        ..LogConfig::default()
    };
    let _log = match devforge_log::init(&config) {
        Ok(guard) => guard,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::FAILURE;
        }
    };

    let result = match cli.command {
        Command::Version { json } => version::run(json),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
