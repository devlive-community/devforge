//! The interpreters of Python on this computer: those on the `PATH`, those version managers keep,
//! and environments a project can use.

use std::path::{Path, PathBuf};

use devforge_native::chosen::within;
use devforge_native::programs::{Variable, home};
use devforge_native::sdk::{self, Place, Sdk};
use serde::Deserialize;

/// The kind of toolchain they are.
pub const KIND: &str = "python";

/// The folders a virtual environment is usually in.
const ENVIRONMENTS: &[&str] = &[".venv", "venv", "env"];

/// Names of interpreters installed beside each other.
const VERSIONED: std::ops::RangeInclusive<u32> = 8..=20;

const ASK: &str = "
import json, os, platform, sys, sysconfig
conda = os.path.isdir(os.path.join(sys.prefix, 'conda-meta'))
own = sys.prefix != getattr(sys, 'base_prefix', sys.prefix)
name = platform.python_implementation().lower()
print(json.dumps({
    'version': platform.python_version(), 'arch': platform.machine(), 'home': sys.prefix,
    'library': sysconfig.get_path('stdlib'),
    'vendor': 'conda' if conda else 'venv' if own else None if name == 'cpython' else name,
}))
";

#[derive(Debug, Deserialize)]
struct Said {
    version: String,
    arch: String,
    home: PathBuf,
    /// The folder of the modules it has built in.
    library: PathBuf,
    vendor: Option<String>,
}

/// Every interpreter of this computer.
pub fn all(variable: &Variable<'_>) -> Vec<(&'static str, PathBuf)> {
    let mut places = sdk::on_path();
    // Where Windows has the programs of an installation.
    let inner = if cfg!(windows) { "" } else { "bin" };
    if let Some(home) = home(variable) {
        let pyenv = if cfg!(windows) {
            ".pyenv/pyenv-win/versions"
        } else {
            ".pyenv/versions"
        };
        places.extend(sdk::beside("pyenv", &home.join(pyenv), inner));
        places.extend(sdk::beside(
            "asdf",
            &home.join(".asdf/installs/python"),
            inner,
        ));
        places.extend(sdk::beside(
            "mise",
            &home.join(".local/share/mise/installs/python"),
            inner,
        ));
        places.extend(sdk::beside(
            "uv",
            &home.join(".local/share/uv/python"),
            inner,
        ));
        for conda in ["miniconda3", "anaconda3", "miniforge3", "mambaforge"] {
            for root in [home.join(conda), Path::new("/opt").join(conda)] {
                places.push(Place {
                    how: "conda",
                    folder: root.join(inner),
                });
                places.extend(sdk::beside("conda", &root.join("envs"), inner));
            }
        }
    }
    if cfg!(windows) {
        if let Some(local) = variable("LOCALAPPDATA").map(PathBuf::from) {
            places.extend(sdk::beside(
                "python.org",
                &local.join("Programs/Python"),
                "",
            ));
            places.extend(sdk::beside("uv", &local.join("uv/python"), ""));
        }
    } else {
        places.extend(sdk::beside(
            "python.org",
            Path::new("/Library/Frameworks/Python.framework/Versions"),
            "bin",
        ));
        for parent in ["/opt/homebrew/opt", "/usr/local/opt"] {
            let kept = sdk::beside("Homebrew", Path::new(parent), "bin");
            places.extend(kept.into_iter().filter(|place| {
                let formula = place.folder.parent().and_then(Path::file_name);
                formula.is_some_and(|name| name.to_string_lossy().starts_with("python@"))
            }));
        }
    }
    let versioned: Vec<String> = VERSIONED.rev().map(|n| format!("python3.{n}")).collect();
    let mut names = vec!["python3", "python"];
    names.extend(versioned.iter().map(String::as_str));
    let mut found = sdk::programs_in(&names, &places);
    // The Windows Store's stand-in only offers to install one.
    found.retain(|(_, program)| !program.to_string_lossy().contains("WindowsApps"));
    let of_xcode = devforge_native::programs::of_xcode("python3");
    found.extend(of_xcode.map(|program| ("Xcode", program)));
    // Several names of one program; an environment's links to that of another.
    let mut seen = Vec::new();
    found.retain(|(_, program)| {
        let folder = program.parent().unwrap_or(program);
        let same = if folder
            .parent()
            .is_some_and(|root| root.join("pyvenv.cfg").is_file())
        {
            folder.to_path_buf()
        } else {
            std::fs::canonicalize(program).unwrap_or_else(|_| program.clone())
        };
        let new = !seen.contains(&same);
        seen.push(same);
        new
    });
    found
}

/// What the interpreter at `program` is.
pub fn describe(program: &Path) -> Option<Sdk> {
    let said = sdk::ask(program, &["-I", "-c", ASK])?;
    let said: Said = serde_json::from_str(said.lines().last()?).ok()?;
    // Python 2 cannot be debugged, nor tell its tests.
    if !said.version.starts_with("3.") {
        return None;
    }
    let home = if sdk::shared(&said.home) {
        said.library
    } else {
        said.home
    };
    Some(Sdk {
        vendor: said.vendor,
        version: sdk::version(&said.version)?,
        arch: said.arch,
        home,
        programs: vec![("python", program.to_path_buf())],
    })
}

/// The interpreter in the folder `dir` the user chose.
pub fn within_folder(dir: &Path) -> Option<PathBuf> {
    let folders = ["bin", "Scripts", ""].map(|inner| dir.join(inner));
    within(&["python3", "python"], folders).into_iter().next()
}

/// The virtual environment nearest to `start`, a folder of `project`.
pub fn environment(project: &Path, start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .take_while(|dir| dir.starts_with(project))
        .flat_map(|dir| ENVIRONMENTS.iter().map(move |name| dir.join(name)))
        .find(|dir| dir.join("pyvenv.cfg").is_file())
}

/// The interpreter of the virtual environment `environment`.
pub fn program(environment: &Path) -> PathBuf {
    if cfg!(windows) {
        environment.join("Scripts").join("python.exe")
    } else {
        environment.join("bin").join("python")
    }
}
