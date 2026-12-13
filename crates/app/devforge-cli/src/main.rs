//! `devforge-cli`: the headless entry point to the DevForge core.

mod index;
mod open_project;
mod plugin;
mod version;

/// The process plugin template `plugin new --runtime process` writes, compiled and tested here
/// so it keeps up with the process SDK.
#[cfg(test)]
#[path = "../templates/process/src/lib.rs"]
mod process_template;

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
    /// Tools for plugin authors.
    #[command(subcommand)]
    Plugin(PluginCommand),
    /// Shared indexes.
    #[command(subcommand)]
    Index(IndexCommand),
}

#[derive(Debug, Subcommand)]
enum IndexCommand {
    /// Build the shared index bundle of a library, e.g. `index build jdk <JDK folder>`, with
    /// the installed plugin that builds that kind.
    Build {
        /// What the library is, e.g. `jdk`.
        kind: String,
        /// The library.
        input: PathBuf,
        /// Folder to write the bundle to (defaults to the current one).
        #[arg(short, long, default_value = ".")]
        output: PathBuf,
        /// Folder of installed plugins; may repeat (defaults to the per-user one).
        #[arg(long = "plugins")]
        plugins: Vec<PathBuf>,
        /// Print machine-readable JSON.
        #[arg(long)]
        json: bool,
    },
}

fn run_index(command: IndexCommand) -> devforge_base::Result<()> {
    match command {
        IndexCommand::Build {
            kind,
            input,
            output,
            mut plugins,
            json,
        } => {
            if plugins.is_empty() {
                let data = open_project::default_data_dir()?;
                plugins.push(
                    devforge_plugin_manager::PluginDirs::under(&data)
                        .root()
                        .to_path_buf(),
                );
            }
            let built = index::build(&plugins, &kind, &input, &output, &index::call_plugin)?;
            if json {
                let text = serde_json::to_string_pretty(&built).map_err(|e| {
                    devforge_base::Error::new("cli.output.serialize-failed")
                        .with("reason", e.to_string())
                })?;
                println!("{text}");
            } else {
                println!(
                    "built {} ({} files) at {}",
                    built.key,
                    built.files,
                    built.path.display()
                );
            }
        }
    }
    Ok(())
}

#[derive(Debug, Subcommand)]
enum PluginCommand {
    /// Write a minimal plugin into a new directory.
    New {
        /// Directory to create.
        dir: PathBuf,
        /// Plugin id, e.g. `com.example.hello`.
        #[arg(long)]
        id: String,
        #[arg(long, value_enum, default_value = "none")]
        runtime: plugin::NewRuntime,
    },
    /// Pack a plugin directory into a `.dfp` package.
    Pack {
        dir: PathBuf,
        /// Output file (defaults to `<id>-<version>.dfp` next to the directory).
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Create an Ed25519 signing key (`<file>` and `<file>.pub`).
    Keygen { output: PathBuf },
    /// Sign a package in place.
    Sign {
        package: PathBuf,
        /// Secret key file written by `keygen`.
        #[arg(long)]
        key: PathBuf,
        /// Add the marketplace countersignature instead of the author signature.
        #[arg(long)]
        marketplace: bool,
    },
    /// Check a package's contents and signatures.
    Verify {
        package: PathBuf,
        /// Trusted marketplace public key (hex); may repeat.
        #[arg(long = "trust-marketplace")]
        marketplaces: Vec<String>,
        /// Trusted author public key (hex); may repeat.
        #[arg(long = "trust-author")]
        authors: Vec<String>,
        /// Fail unless the package reaches this trust level.
        #[arg(long, value_enum)]
        require: Option<plugin::RequiredTrust>,
        /// Print machine-readable JSON.
        #[arg(long)]
        json: bool,
    },
}

fn run_plugin(command: PluginCommand) -> devforge_base::Result<()> {
    match command {
        PluginCommand::New { dir, id, runtime } => {
            for path in plugin::new_plugin(&dir, &id, runtime)? {
                println!("created {}", path.display());
            }
        }
        PluginCommand::Pack { dir, output } => {
            let path = plugin::pack(&dir, output.as_deref())?;
            println!("packed {}", path.display());
        }
        PluginCommand::Keygen { output } => {
            let public = plugin::keygen(&output)?;
            println!("public key {public}");
        }
        PluginCommand::Sign {
            package,
            key,
            marketplace,
        } => {
            let public = plugin::sign(&package, &key, marketplace)?;
            println!("signed {} with {public}", package.display());
        }
        PluginCommand::Verify {
            package,
            marketplaces,
            authors,
            require,
            json,
        } => {
            let report = plugin::verify(&package, &marketplaces, &authors, require)?;
            let output = if json {
                serde_json::to_string_pretty(&report).map_err(|e| {
                    devforge_base::Error::new("cli.output.serialize-failed")
                        .with("reason", e.to_string())
                })?
            } else {
                report.render_text()
            };
            println!("{output}");
        }
    }
    Ok(())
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
        Command::Plugin(command) => run_plugin(command),
        Command::Index(command) => run_index(command),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
