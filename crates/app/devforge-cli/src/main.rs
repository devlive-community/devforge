//! `devforge-cli`: the headless entry point to the DevForge core.

mod open_project;
mod version;

use std::path::PathBuf;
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
    /// Start the core headless, open a project directory and print what it knows about it.
    OpenProject {
        /// Project root directory.
        path: PathBuf,
        /// Application data directory (defaults to the per-user location).
        #[arg(long)]
        data_dir: Option<PathBuf>,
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
        Command::OpenProject {
            path,
            data_dir,
            json,
        } => open_project::run(&path, data_dir.as_deref(), json),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
