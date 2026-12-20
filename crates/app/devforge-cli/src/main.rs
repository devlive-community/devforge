//! `devforge-cli`: the headless entry point to the DevForge core.

mod index;
mod inspect;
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
    /// Report the problems of a project folder as the IDE's inspections find them, for CI.
    Inspect {
        /// Project root directory.
        project: PathBuf,
        /// JDK to compile Java against (defaults to JAVA_HOME or the `java` on the PATH).
        #[arg(long)]
        jdk: Option<PathBuf>,
        /// Library jars, separated as in the PATH (`:`, or `;` on Windows).
        #[arg(long)]
        classpath: Option<std::ffi::OsString>,
        /// Source folder; may repeat (defaults to every source file of the project).
        #[arg(long = "source-root")]
        source_roots: Vec<PathBuf>,
        /// Only report on this file or folder; may repeat.
        #[arg(long = "path")]
        paths: Vec<PathBuf>,
        /// How to print the report.
        #[arg(long, value_enum, default_value = "text")]
        format: ReportFormat,
        /// Write the report to this file instead of standard output.
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// The severity that fails the command (exit code 1).
        #[arg(long, value_enum, default_value = "error")]
        fail_on: FailOnArg,
        /// Folder of installed plugins; may repeat (defaults to the per-user one).
        #[arg(long = "plugins")]
        plugins: Vec<PathBuf>,
    },
}

#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum ReportFormat {
    Text,
    Json,
    Sarif,
}

#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum FailOnArg {
    Error,
    Warning,
    Never,
}

/// Folders of installed plugins: those given, else the per-user one.
fn plugin_roots(mut plugins: Vec<PathBuf>) -> devforge_base::Result<Vec<PathBuf>> {
    if plugins.is_empty() {
        let data = open_project::default_data_dir()?;
        plugins.push(
            devforge_plugin_manager::PluginDirs::under(&data)
                .root()
                .to_path_buf(),
        );
    }
    Ok(plugins)
}

/// Runs `inspect`: whether the report fails at the severity asked for.
#[allow(clippy::too_many_arguments)]
fn run_inspect(
    project: PathBuf,
    jdk: Option<PathBuf>,
    classpath: Option<std::ffi::OsString>,
    source_roots: Vec<PathBuf>,
    paths: Vec<PathBuf>,
    format: ReportFormat,
    output: Option<PathBuf>,
    fail_on: FailOnArg,
    plugins: Vec<PathBuf>,
) -> devforge_base::Result<bool> {
    let options = inspect::Options {
        project,
        jdk,
        classpath: classpath
            .map(|list| std::env::split_paths(&list).collect())
            .unwrap_or_default(),
        source_roots,
        paths,
    };
    let report = inspect::inspect(&plugin_roots(plugins)?, &options, &inspect::call_plugin)?;
    let serialize = |value: &serde_json::Value| {
        serde_json::to_string_pretty(value).map_err(|e| {
            devforge_base::Error::new("cli.output.serialize-failed").with("reason", e.to_string())
        })
    };
    let text = match format {
        ReportFormat::Text => report.render_text(),
        ReportFormat::Json => serialize(&serde_json::json!(report))?,
        ReportFormat::Sarif => serialize(&report.to_sarif())?,
    };
    match output {
        Some(path) => std::fs::write(&path, format!("{text}\n")).map_err(|e| {
            devforge_base::Error::new("cli.io")
                .with("path", path.display().to_string())
                .with("reason", e.to_string())
        })?,
        None => println!("{text}"),
    }
    let fail_on = match fail_on {
        FailOnArg::Error => inspect::FailOn::Error,
        FailOnArg::Warning => inspect::FailOn::Warning,
        FailOnArg::Never => inspect::FailOn::Never,
    };
    Ok(report.fails(fail_on))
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
            plugins,
            json,
        } => {
            let plugins = plugin_roots(plugins)?;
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
        Command::Inspect {
            project,
            jdk,
            classpath,
            source_roots,
            paths,
            format,
            output,
            fail_on,
            plugins,
        } => match run_inspect(
            project,
            jdk,
            classpath,
            source_roots,
            paths,
            format,
            output,
            fail_on,
            plugins,
        ) {
            // The problems were reported: the build fails without another message.
            Ok(true) => return ExitCode::from(1),
            Ok(false) => Ok(()),
            // An inspection that could not run is told apart from one that found problems.
            Err(error) => {
                eprintln!("error: {error}");
                return ExitCode::from(2);
            }
        },
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
